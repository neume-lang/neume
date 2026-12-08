//! Bounded reduction of checked values before score scheduling.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use neume_package::{PackageValue, StableKey};

use super::{
    CompileDiagnostic, CoreExpr, CoreForm, DslType, Expr, FiniteOp, Span, integer_result,
    local_origin,
};
use crate::MatchPattern;

type Scope<'a> = Rc<BTreeMap<String, Rc<Value<'a>>>>;
const MAX_REDUCTIONS: usize = 2_048;
const MAX_REDUCTION_DEPTH: usize = 256;
const MAX_FAMILY_NODES: usize = 4_096;

enum Value<'a> {
    Atom(PackageValue),
    List(Vec<Rc<Self>>),
    Record(BTreeMap<String, Rc<Self>>),
    Tagged(String, Rc<Self>),
    Function {
        names: &'a [(String, DslType)],
        body: &'a CoreExpr,
        captures: Scope<'a>,
    },
    Score(ScoreTerm),
    Handlers(Vec<Rc<Handler<'a>>>),
    Resume(Resumption<'a>),
    Instance(Instance<'a>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScoreTerm {
    pub(crate) expr: Arc<Expr>,
    nodes: usize,
}

impl ScoreTerm {
    fn new(expr: Expr, nodes: usize, span: Span) -> Result<Self, CompileDiagnostic> {
        if nodes > 4_096 {
            return Err(CompileDiagnostic::new(
                "dsl.score-term-budget",
                span,
                "prepared score expression exceeds 4096 nodes",
            ));
        }
        Ok(Self {
            expr: Arc::new(expr),
            nodes,
        })
    }
}

impl Value<'_> {
    fn unpack(data: PackageValue) -> Rc<Self> {
        Rc::new(match data {
            PackageValue::List(items) => Self::List(items.into_iter().map(Self::unpack).collect()),
            PackageValue::Record(fields) => Self::Record(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.as_str().to_owned(), Self::unpack(value)))
                    .collect(),
            ),
            PackageValue::Variant { tag, value } => {
                Self::Tagged(tag.as_str().to_owned(), Self::unpack(*value))
            }
            data => Self::Atom(data),
        })
    }

    fn package(&self) -> Option<PackageValue> {
        match self {
            Self::Atom(data) => Some(data.clone()),
            Self::List(items) => Some(PackageValue::List(
                items
                    .iter()
                    .map(|value| value.package())
                    .collect::<Option<_>>()?,
            )),
            Self::Record(fields) => Some(PackageValue::Record(
                fields
                    .iter()
                    .map(|(key, value)| Some((StableKey::new(key.clone()).ok()?, value.package()?)))
                    .collect::<Option<_>>()?,
            )),
            Self::Tagged(tag, value) => Some(PackageValue::Variant {
                tag: StableKey::new(tag.clone()).ok()?,
                value: Box::new(value.package()?),
            }),
            Self::Function { .. }
            | Self::Score(_)
            | Self::Handlers(_)
            | Self::Resume(_)
            | Self::Instance(_) => None,
        }
    }

    fn fits(&self, remaining: &mut usize) -> bool {
        let size = match self {
            Self::Score(term) => term.nodes,
            _ => 1,
        };
        let Some(rest) = remaining.checked_sub(size) else {
            return false;
        };
        *remaining = rest;
        match self {
            Self::List(items) => items.iter().all(|item| item.fits(remaining)),
            Self::Record(fields) => fields.values().all(|value| value.fits(remaining)),
            Self::Tagged(_, value) => value.fits(remaining),
            _ => true,
        }
    }
}

struct Reducer<'a> {
    definitions: BTreeMap<&'a str, &'a CoreExpr>,
    providers: &'a crate::RuntimeProviders,
    fuel: usize,
    depth: usize,
    span: Span,
}

#[derive(Clone)]
struct Handler<'a> {
    instance: Instance<'a>,
    clauses: &'a BTreeMap<String, CoreExpr>,
    captures: Scope<'a>,
    state: Option<Item<'a>>,
    resumes: Option<u8>,
    forward: Option<&'a BTreeSet<String>>,
    visibility: Visibility<'a>,
}

#[derive(Clone, Default)]
enum Visibility<'a> {
    #[default]
    Closed,
    Open {
        names: &'a BTreeSet<String>,
        scope: Scope<'a>,
    },
}

impl<'a> Visibility<'a> {
    fn new(names: Option<&'a BTreeSet<String>>, scope: &Scope<'a>) -> Self {
        names.map_or(Self::Closed, |names| Self::Open {
            names,
            scope: scope.clone(),
        })
    }

    fn classify(&self, request: &mut Request<'a>) {
        request.tunneled = match self {
            Self::Closed => false,
            Self::Open { names, scope } => !names.iter().any(|name| {
                Instance::resolve(name, scope)
                    .is_some_and(|instance| instance.same(&request.instance))
            }),
        };
    }
}

#[derive(Clone)]
enum Instance<'a> {
    Global(&'a str),
    Local(Rc<()>),
}

impl<'a> Instance<'a> {
    fn resolve(name: &'a str, scope: &Scope<'a>) -> Option<Self> {
        if super::checked_effects::dynamic_instance(name) {
            let Value::Instance(identity) = scope.get(name)?.as_ref() else {
                return None;
            };
            Some(identity.clone())
        } else {
            Some(Self::Global(name))
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Global(left), Self::Global(right)) => left == right,
            (Self::Local(left), Self::Local(right)) => Rc::ptr_eq(left, right),
            _ => false,
        }
    }
}

struct Resumption<'a> {
    remaining: Cell<u8>,
    follow: Continuation<'a>,
    handler: Rc<Handler<'a>>,
    clause: Option<Rc<()>>,
}

type Item<'a> = Rc<Value<'a>>;
type Fold<'a> = Result<Flow<'a>, CompileDiagnostic>;
type Continuation<'a> = Rc<dyn Fn(&mut Reducer<'a>, Item<'a>) -> Fold<'a> + 'a>;

enum Flow<'a> {
    Value(Item<'a>),
    Missing,
    Request(Box<Request<'a>>),
}

struct Request<'a> {
    instance: Instance<'a>,
    operation: &'a str,
    arguments: Vec<Item<'a>>,
    resume: Continuation<'a>,
    /// An open call leaves this request to the next caller that names its instance.
    tunneled: bool,
    /// Matching, visible layers to bypass once the request is named.
    skip: u16,
    /// Clauses whose resumptions emitted this request from their computation.
    resumed_from: Vec<Rc<()>>,
}

impl<'a> Flow<'a> {
    fn ready(self) -> Option<Item<'a>> {
        match self {
            Self::Value(value) => Some(value),
            Self::Request(_) | Self::Missing => None,
        }
    }
}

fn produced(value: Value<'_>) -> Flow<'_> {
    Flow::Value(Rc::new(value))
}

impl<'a> Reducer<'a> {
    // Sequencing a suspended computation appends the remaining work to its request.
    fn then(
        &mut self,
        flow: Flow<'a>,
        next: impl FnOnce(&mut Self, Item<'a>) -> Fold<'a> + Clone + 'a,
    ) -> Fold<'a> {
        match flow {
            Flow::Value(value) => next(self, value),
            Flow::Missing => Ok(Flow::Missing),
            Flow::Request(mut request) => {
                let resume = request.resume;
                request.resume = Rc::new(move |reducer, answer| {
                    let flow = resume(reducer, answer)?;
                    reducer.then(flow, next.clone())
                });
                Ok(Flow::Request(request))
            }
        }
    }

    fn map_requests(
        flow: Flow<'a>,
        rewrite: impl Fn(&mut Request<'a>) -> Result<(), CompileDiagnostic> + Clone + 'a,
    ) -> Fold<'a> {
        let Flow::Request(mut request) = flow else {
            return Ok(flow);
        };
        rewrite(&mut request)?;
        let resume = request.resume;
        request.resume = Rc::new(move |reducer, value| {
            reducer.bounded(|reducer| {
                let flow = resume(reducer, value)?;
                Self::map_requests(flow, rewrite.clone())
            })
        });
        Ok(Flow::Request(request))
    }

    fn eval_many(
        &mut self,
        mut terms: impl Iterator<Item = &'a CoreExpr> + Clone + 'a,
        scope: Scope<'a>,
        mut values: Vec<Item<'a>>,
        next: impl FnOnce(&mut Self, Vec<Item<'a>>) -> Fold<'a> + Clone + 'a,
    ) -> Fold<'a> {
        while let Some(term) = terms.next() {
            match self.expr(term, &scope)? {
                Flow::Value(value) => values.push(value),
                Flow::Missing => return Ok(Flow::Missing),
                pending @ Flow::Request(_) => {
                    return self.then(pending, move |reducer, value| {
                        values.push(value);
                        reducer.eval_many(terms, scope, values, next)
                    });
                }
            }
        }
        next(self, values)
    }

    fn expr(&mut self, expr: &'a CoreExpr, scope: &Scope<'a>) -> Fold<'a> {
        if let Some(value) = &expr.value {
            return Ok(Flow::Value(Value::unpack(value.clone())));
        }
        self.form(&expr.form, scope)
    }

    fn reference(&mut self, name: &str, scope: &Scope<'a>) -> Fold<'a> {
        if let Some(value) = scope.get(name) {
            return Ok(Flow::Value(Rc::clone(value)));
        }
        match self.definitions.get(name).copied() {
            Some(expr) => self.expr(expr, &Scope::default()),
            None => Ok(Flow::Missing),
        }
    }

    fn apply(
        &mut self,
        callee: Flow<'a>,
        arguments: &'a [CoreExpr],
        scope: Scope<'a>,
        visible: Option<&'a BTreeSet<String>>,
    ) -> Fold<'a> {
        let Some(names) = visible else {
            return self.then(callee, move |reducer, callee| {
                reducer.eval_many(
                    arguments.iter(),
                    scope,
                    Vec::new(),
                    move |reducer, values| reducer.invoke(&callee, values, None),
                )
            });
        };
        let visibility = Visibility::new(Some(names), &scope);
        self.then(callee, move |reducer, callee| {
            reducer.eval_many(
                arguments.iter(),
                scope,
                Vec::new(),
                move |reducer, values| {
                    let flow = reducer.invoke(&callee, values, None)?;
                    Reducer::map_requests(flow, move |request| {
                        visibility.classify(request);
                        Ok(())
                    })
                },
            )
        })
    }

    fn invoke(
        &mut self,
        callee: &Value<'a>,
        values: Vec<Item<'a>>,
        resume: Option<Resumption<'a>>,
    ) -> Fold<'a> {
        let Value::Function {
            names,
            body,
            captures,
        } = callee
        else {
            return Ok(Flow::Missing);
        };
        if names.len() != values.len() {
            return Ok(Flow::Missing);
        }
        let mut scope = captures.clone();
        let locals = Rc::make_mut(&mut scope);
        for ((name, ty), value) in names.iter().zip(values) {
            let origin = match ty {
                DslType::EffectInstance { identity, .. } => identity.clone(),
                _ => local_origin(name),
            };
            locals.insert(origin, value);
        }
        if let Some(resume) = resume {
            locals.insert("$resume".to_owned(), Rc::new(Value::Resume(resume)));
        }
        self.expr(body, &scope)
    }

    fn bounded(&mut self, step: impl FnOnce(&mut Self) -> Fold<'a>) -> Fold<'a> {
        if self.depth == MAX_REDUCTION_DEPTH {
            return Err(CompileDiagnostic::new(
                "dsl.expansion-budget",
                self.span,
                "constant computation exceeds 256 nested reductions",
            ));
        }
        self.fuel = self.fuel.checked_sub(1).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.expansion-budget",
                self.span,
                "constant computation exceeds 2048 reductions",
            )
        })?;
        self.depth += 1;
        let result = step(self);
        self.depth -= 1;
        result
    }

    fn form(&mut self, form: &'a CoreForm, scope: &Scope<'a>) -> Fold<'a> {
        self.bounded(|reducer| reducer.reduce_form(form, scope))
    }

    fn handle(&mut self, flow: Flow<'a>, handler: Rc<Handler<'a>>) -> Fold<'a> {
        let Flow::Request(mut request) = flow else {
            return Ok(flow);
        };
        let matches = !request.tunneled && request.instance.same(&handler.instance);
        let masked = matches && request.skip > 0;
        if masked {
            request.skip -= 1;
        }
        if !matches
            || masked
            || handler
                .forward
                .is_some_and(|names| names.contains(request.operation))
        {
            let resume = request.resume;
            request.resume = Rc::new(move |reducer, value| {
                let flow = resume(reducer, value)?;
                reducer.handle(flow, handler.clone())
            });
            return Ok(Flow::Request(request));
        }
        let Request {
            operation,
            arguments,
            resume,
            ..
        } = *request;
        self.bounded(|reducer| {
            let Some(clause) = handler.clauses.get(operation) else {
                return Err(CompileDiagnostic::new(
                    "dsl.missing-handler-clause",
                    reducer.span,
                    format!("handler has no clause or explicit forwarding for `{operation}`"),
                ));
            };
            let open_clause = clause.ty.has_open_call_row();
            let callee = reducer.expr(clause, &handler.captures)?;
            reducer.then(callee, move |reducer, callee| {
                let visibility = handler.visibility.clone();
                if let Some(limit) = handler.resumes {
                    let values = handler.state.iter().cloned().chain(arguments).collect();
                    let clause = open_clause.then(|| Rc::new(()));
                    let resumption = Resumption {
                        remaining: Cell::new(limit),
                        follow: resume,
                        handler,
                        clause: clause.clone(),
                    };
                    let answer = reducer.invoke(&callee, values, Some(resumption))?;
                    let Some(clause) = clause else {
                        return Ok(answer);
                    };
                    Self::map_requests(answer, move |request| {
                        if let Some(index) = request
                            .resumed_from
                            .iter()
                            .position(|origin| Rc::ptr_eq(origin, &clause))
                        {
                            request.resumed_from.swap_remove(index);
                        } else {
                            visibility.classify(request);
                        }
                        Ok(())
                    })
                } else {
                    let answer = reducer.invoke(&callee, arguments, None)?;
                    let answer = if open_clause {
                        Self::map_requests(answer, move |request| {
                            visibility.classify(request);
                            Ok(())
                        })?
                    } else {
                        answer
                    };
                    reducer.then(answer, move |reducer, value| {
                        let flow = resume(reducer, value)?;
                        reducer.handle(flow, handler)
                    })
                }
            })
        })
    }

    fn resume(
        &mut self,
        continuation: &Value<'a>,
        value: Item<'a>,
        state: Option<Item<'a>>,
    ) -> Fold<'a> {
        let Value::Resume(resumption) = continuation else {
            return Ok(Flow::Missing);
        };
        let Some(remaining) = resumption.remaining.get().checked_sub(1) else {
            return Err(CompileDiagnostic::new(
                "dsl.resumption-count",
                self.span,
                "a handler clause exceeded its resumption limit",
            ));
        };
        resumption.remaining.set(remaining);
        let mut branch = resumption.handler.clone();
        if let Some(state) = state {
            Rc::make_mut(&mut branch).state = Some(state);
        }
        self.bounded(move |reducer| {
            let flow = (resumption.follow)(reducer, value)?;
            let flow = reducer.handle(flow, branch)?;
            let Some(clause) = resumption.clause.clone() else {
                return Ok(flow);
            };
            Self::map_requests(flow, move |request| {
                request.resumed_from.push(clause.clone());
                Ok(())
            })
        })
    }

    fn select(
        &mut self,
        mut cases: &'a [super::CoreCase],
        value: Item<'a>,
        scope: Scope<'a>,
    ) -> Fold<'a> {
        while let Some((case, remaining)) = cases.split_first() {
            cases = remaining;
            let mut inner = scope.clone();
            if !bind(&case.pat, &value, &mut inner) {
                continue;
            }
            let Some(condition) = &case.guard else {
                return self.expr(&case.body, &inner);
            };
            match self.expr(condition, &inner)? {
                Flow::Value(guard) => match guard.as_ref() {
                    Value::Atom(PackageValue::Bool(true)) => return self.expr(&case.body, &inner),
                    Value::Atom(PackageValue::Bool(false)) => {}
                    _ => return Ok(Flow::Missing),
                },
                pending => {
                    return self.then(pending, move |reducer, guard| match guard.as_ref() {
                        Value::Atom(PackageValue::Bool(true)) => reducer.expr(&case.body, &inner),
                        Value::Atom(PackageValue::Bool(false)) => {
                            reducer.select(cases, value, scope)
                        }
                        _ => Ok(Flow::Missing),
                    });
                }
            }
        }
        Err(CompileDiagnostic::new(
            "dsl.no-case",
            self.span,
            "no match arm accepted this value",
        ))
    }

    fn reduce_form(&mut self, form: &'a CoreForm, scope: &Scope<'a>) -> Fold<'a> {
        match form {
            CoreForm::Literal(data) => Ok(Flow::Value(Value::unpack(data.clone()))),
            CoreForm::Reference(name) => self.reference(name, scope),
            CoreForm::Project { record, field } => {
                let record = self.expr(record, scope)?;
                self.then(record, move |_, record| {
                    Ok(match record.as_ref() {
                        Value::Record(fields) => fields
                            .get(field)
                            .cloned()
                            .map_or(Flow::Missing, Flow::Value),
                        _ => Flow::Missing,
                    })
                })
            }
            CoreForm::UpdateRecord { record, fields } => {
                let record = self.expr(record, scope)?;
                let scope = scope.clone();
                self.then(record, move |reducer, record| {
                    let Value::Record(existing) = record.as_ref() else {
                        return Ok(Flow::Missing);
                    };
                    let mut updated = existing.clone();
                    reducer.eval_many(fields.values(), scope, Vec::new(), move |_, values| {
                        updated.extend(fields.keys().cloned().zip(values));
                        Ok(produced(Value::Record(updated)))
                    })
                })
            }
            CoreForm::IntegerOp {
                operator,
                left,
                right,
            } => {
                let left = self.expr(left, scope)?;
                let scope = scope.clone();
                self.then(left, move |reducer, left| {
                    let right = reducer.expr(right, &scope)?;
                    reducer.then(right, move |reducer, right| {
                        let value = integer_result(
                            operator,
                            left.package().as_ref(),
                            right.package().as_ref(),
                            reducer.span,
                        )?;
                        Ok(value.map_or(Flow::Missing, |value| Flow::Value(Value::unpack(value))))
                    })
                })
            }
            CoreForm::List(items) => {
                self.eval_many(items.iter(), scope.clone(), Vec::new(), |_, items| {
                    Ok(produced(Value::List(items)))
                })
            }
            CoreForm::Record(fields) => {
                self.eval_many(fields.values(), scope.clone(), Vec::new(), |_, values| {
                    Ok(produced(Value::Record(
                        fields.keys().cloned().zip(values).collect(),
                    )))
                })
            }
            CoreForm::Function { parameters, body } => Ok(produced(Value::Function {
                names: parameters,
                body,
                captures: scope.clone(),
            })),
            CoreForm::Call {
                function,
                arguments,
                visible,
            } => {
                let callee = self.reference(function, scope)?;
                self.apply(callee, arguments, scope.clone(), visible.as_ref())
            }
            CoreForm::Invoke {
                callee,
                arguments,
                visible,
            } => {
                let callee = self.expr(callee, scope)?;
                self.apply(callee, arguments, scope.clone(), visible.as_ref())
            }
            CoreForm::ForeignCall {
                provider,
                handler,
                operation,
                result,
                arguments,
            } => {
                let binding = self.providers.get(provider, handler).ok_or_else(|| {
                    super::checked_effects::missing_provider(provider, handler, self.span)
                })?;
                let description =
                    format!("provider `{provider}` handler `{handler}` operation `{operation}`");
                let signature = binding
                    .operations
                    .get(operation)
                    .filter(|signature| {
                        &signature.result == result
                            && signature
                                .parameters
                                .iter()
                                .eq(arguments.iter().map(|arg| &arg.ty))
                    })
                    .ok_or_else(|| {
                        CompileDiagnostic::new(
                            "dsl.foreign-handler-signature",
                            self.span,
                            format!("{description} does not match the checked operation"),
                        )
                    })?;
                self.eval_many(arguments.iter(), scope.clone(), Vec::new(), move |reducer, values| {
                    let mut budget = MAX_FAMILY_NODES;
                    let values = values.iter().zip(&signature.parameters).map(|(value, ty)| {
                        if value.fits(&mut budget)
                            && let Some(value) = value.package()
                            && crate::runtime_providers::matches_value(ty, &value)
                        {
                            return Ok(value);
                        }
                        Err(CompileDiagnostic::new("dsl.foreign-provider-argument", reducer.span,
                            format!("{description} requires bounded portable data of type `{ty}`")))
                    }).collect::<Result<Vec<_>, _>>()?;
                    let value = (binding.invoke)(operation, &values).map_err(|error| {
                        CompileDiagnostic::new("dsl.foreign-provider-call", reducer.span, format!("{description} failed: {error}"))
                    })?;
                    if !crate::runtime_providers::matches_value(result, &value) {
                        return Err(CompileDiagnostic::new("dsl.foreign-provider-result", reducer.span,
                            format!("{description} must return bounded portable data of type `{result}`")));
                    }
                    Ok(Flow::Value(Value::unpack(value)))
                })
            }
            CoreForm::Perform {
                instance,
                operation,
                arguments,
            } => {
                let Some(instance) = Instance::resolve(instance, scope) else {
                    return Ok(Flow::Missing);
                };
                self.eval_many(
                    arguments.iter(),
                    scope.clone(),
                    Vec::new(),
                    move |_, arguments| {
                        Ok(Flow::Request(Box::new(Request {
                            instance,
                            operation,
                            arguments,
                            resume: Rc::new(|_, value| Ok(Flow::Value(value))),
                            tunneled: false,
                            skip: 0,
                            resumed_from: Vec::new(),
                        })))
                    },
                )
            }
            CoreForm::Mask { instance, body } => {
                let Some(instance) = Instance::resolve(instance, scope) else {
                    return Ok(Flow::Missing);
                };
                let flow = self.expr(body, scope)?;
                let span = self.span;
                Self::map_requests(flow, move |request| {
                    if !request.tunneled && request.instance.same(&instance) {
                        request.skip = request
                            .skip
                            .checked_add(1)
                            .ok_or_else(|| super::checked_effects::mask_depth(span))?;
                    }
                    Ok(())
                })
            }
            CoreForm::WithInstance { instance, body, .. } => {
                let mut scope = scope.clone();
                Rc::make_mut(&mut scope).insert(
                    instance.clone(),
                    Rc::new(Value::Instance(Instance::Local(Rc::new(())))),
                );
                self.expr(body, &scope)
            }
            CoreForm::InstanceRef(instance) => Ok(Instance::resolve(instance, scope)
                .map_or(Flow::Missing, |identity| {
                    produced(Value::Instance(identity))
                })),
            CoreForm::Handle {
                instance,
                clauses,
                body,
                visible,
            } => {
                let Some(instance) = Instance::resolve(instance, scope) else {
                    return Ok(Flow::Missing);
                };
                let handler = Rc::new(Handler {
                    instance,
                    clauses,
                    captures: scope.clone(),
                    state: None,
                    resumes: None,
                    forward: None,
                    visibility: Visibility::new(visible.as_ref(), scope),
                });
                let flow = self.expr(body, scope)?;
                self.handle(flow, handler)
            }
            CoreForm::HandlerValue {
                instance,
                clauses,
                state,
                resumes,
                forward,
            } => {
                let Some(instance) = Instance::resolve(instance, scope) else {
                    return Ok(Flow::Missing);
                };
                let captures = scope.clone();
                let make = move |state| {
                    Ok(produced(Value::Handlers(vec![Rc::new(Handler {
                        instance,
                        clauses,
                        captures,
                        state,
                        resumes: Some(*resumes),
                        forward: Some(forward),
                        visibility: Visibility::Closed,
                    })])))
                };
                if let Some(initial) = state {
                    let initial = self.expr(initial, scope)?;
                    self.then(initial, move |_, value| make(Some(value)))
                } else {
                    make(None)
                }
            }
            CoreForm::ComposeHandlers(operands) => self.eval_many(
                operands.iter(),
                scope.clone(),
                Vec::new(),
                |reducer, values| {
                    let mut layers = Vec::new();
                    for value in values {
                        let Value::Handlers(handlers) = value.as_ref() else {
                            return Ok(Flow::Missing);
                        };
                        if layers.len() + handlers.len()
                            > super::checked_effects::MAX_HANDLER_LAYERS
                        {
                            return Err(CompileDiagnostic::new(
                                "dsl.handler-composition-budget",
                                reducer.span,
                                "prepared handler stack exceeds the layer limit",
                            ));
                        }
                        layers.extend_from_slice(handlers);
                    }
                    Ok(produced(Value::Handlers(layers)))
                },
            ),
            CoreForm::HandleWith {
                handler,
                body,
                visible,
            } => {
                let handler = self.expr(handler, scope)?;
                let scope = scope.clone();
                self.then(handler, move |reducer, handler| {
                    let Value::Handlers(handlers) = handler.as_ref() else {
                        return Ok(Flow::Missing);
                    };
                    let mut flow = reducer.expr(body, &scope)?;
                    for (index, layer) in handlers.iter().enumerate().rev() {
                        let mut layer = layer.clone();
                        if let Some(Some(names)) = visible.get(index) {
                            Rc::make_mut(&mut layer).visibility =
                                Visibility::new(Some(names), &scope);
                        }
                        flow = reducer.handle(flow, layer)?;
                    }
                    Ok(flow)
                })
            }
            CoreForm::Resume(value) => self.resume_form(value, None, scope),
            CoreForm::ResumeWith { value, state } => self.resume_form(value, Some(state), scope),
            CoreForm::Finite {
                operation,
                arguments,
            } => self.eval_many(
                arguments.iter(),
                scope.clone(),
                Vec::new(),
                move |reducer, values| reducer.reduce_finite(*operation, arguments, values),
            ),
            CoreForm::Bind { pat, value, body } => {
                let value = self.expr(value, scope)?;
                let mut scope = scope.clone();
                self.then(value, move |reducer, value| {
                    if !bind(pat, &value, &mut scope) {
                        return Ok(Flow::Missing);
                    }
                    reducer.expr(body, &scope)
                })
            }
            CoreForm::Select { value, cases } => {
                let value = self.expr(value, scope)?;
                let scope = scope.clone();
                self.then(value, move |reducer, value| {
                    reducer.select(cases, value, scope)
                })
            }
            CoreForm::Variant { label, payload } => {
                let value = match payload {
                    Some(expr) => self.expr(expr, scope)?,
                    None => Flow::Value(Value::unpack(PackageValue::Unit)),
                };
                self.then(value, |_, value| {
                    Ok(produced(Value::Tagged(label.clone(), value)))
                })
            }
            CoreForm::ScorePattern(source) => Ok(produced(Value::Score(ScoreTerm::new(
                Expr::MiniString {
                    source: source.clone(),
                },
                1,
                self.span,
            )?))),
            CoreForm::ScoreTransform { name, arguments } => self.eval_many(
                arguments.iter(),
                scope.clone(),
                Vec::new(),
                |reducer, values| {
                    let Some(args) = arguments
                        .iter()
                        .zip(values)
                        .map(|(arg, value)| score_argument(&arg.ty, &value))
                        .collect::<Option<Vec<_>>>()
                    else {
                        return Ok(Flow::Missing);
                    };
                    Ok(produced(Value::Score(ScoreTerm::new(
                        Expr::Call {
                            span: Span::default(),
                            func: name.clone(),
                            args,
                            kwargs: Vec::new(),
                        },
                        1 + arguments.len(),
                        reducer.span,
                    )?)))
                },
            ),
            CoreForm::Apply { value, transform } => {
                self.combine_score(value, transform, scope, |left, right| Expr::Pipe {
                    span: Span::default(),
                    left,
                    right,
                })
            }
            CoreForm::Sequential { first, second } if first.ty == DslType::Pattern => self
                .combine_score(first, second, scope, |left, right| Expr::Compose {
                    left,
                    right,
                }),
            CoreForm::Sequential { first, second }
                if super::value_forms::is_score_transform(&first.ty) =>
            {
                self.combine_score(first, second, scope, |left, right| Expr::Call {
                    span: Span::default(),
                    func: "compose".to_owned(),
                    args: vec![*left, *right],
                    kwargs: Vec::new(),
                })
            }
            CoreForm::Parallel { left, right } if left.ty == DslType::Pattern => self
                .combine_score(left, right, scope, |left, right| Expr::Stack {
                    left,
                    right,
                }),
            _ => Ok(Flow::Missing),
        }
    }

    fn resume_form(
        &mut self,
        value: &'a CoreExpr,
        state: Option<&'a CoreExpr>,
        scope: &Scope<'a>,
    ) -> Fold<'a> {
        let Some(continuation) = scope.get("$resume").cloned() else {
            return Ok(Flow::Missing);
        };
        let flow = self.expr(value, scope)?;
        let scope = scope.clone();
        self.then(flow, move |reducer, value| {
            if let Some(state) = state {
                let change = reducer.expr(state, &scope)?;
                reducer.then(change, move |reducer, state| {
                    reducer.resume(&continuation, value, Some(state))
                })
            } else {
                reducer.resume(&continuation, value, None)
            }
        })
    }

    fn reduce_finite(
        &mut self,
        operation: FiniteOp,
        arguments: &'a [CoreExpr],
        values: Vec<Item<'a>>,
    ) -> Fold<'a> {
        match (operation, values.as_slice()) {
            (FiniteOp::Family, _) => self.bounded_family(values),
            (FiniteOp::Map, [_, _, images @ ..]) => {
                let (DslType::Axis(source), DslType::Axis(target)) =
                    (&arguments[0].ty, &arguments[1].ty)
                else {
                    return Ok(Flow::Missing);
                };
                let Some(data) = images
                    .iter()
                    .map(|image| image.package())
                    .collect::<Option<Vec<_>>>()
                else {
                    return Ok(Flow::Missing);
                };
                super::axes::checked_map(source, target, &data, self.span)?;
                Ok(Flow::Value(Value::unpack(PackageValue::List(data))))
            }
            (FiniteOp::Lookup, [table, index]) => {
                let (Value::List(table), Value::Atom(PackageValue::Integer(index))) =
                    (table.as_ref(), index.as_ref())
                else {
                    return Ok(Flow::Missing);
                };
                let found = usize::try_from(*index)
                    .ok()
                    .and_then(|offset| table.get(offset))
                    .cloned()
                    .ok_or_else(|| {
                        CompileDiagnostic::new(
                            "dsl.index-offset",
                            self.span,
                            "index falls outside the table",
                        )
                    })?;
                Ok(Flow::Value(found))
            }
            (FiniteOp::Reindex, [table, map]) => {
                let (
                    Value::List(table),
                    Some(PackageValue::List(images)),
                    DslType::IndexMap { source, target },
                ) = (table.as_ref(), map.package(), &arguments[1].ty)
                else {
                    return Ok(Flow::Missing);
                };
                let map = super::axes::checked_map(source, target, &images, self.span)?;
                let entries = map
                    .pull_back(table)
                    .map_err(|cause| super::axes::finite_error(self.span, &cause))?;
                self.bounded_family(entries)
            }
            (FiniteOp::ComposeMaps, [first, second]) => {
                let (Some(PackageValue::List(first)), Some(PackageValue::List(second))) =
                    (first.package(), second.package())
                else {
                    return Ok(Flow::Missing);
                };
                let (
                    DslType::IndexMap {
                        source,
                        target: middle,
                    },
                    DslType::IndexMap {
                        source: next,
                        target,
                    },
                ) = (&arguments[0].ty, &arguments[1].ty)
                else {
                    return Ok(Flow::Missing);
                };
                let first = super::axes::checked_map(source, middle, &first, self.span)?;
                let second = super::axes::checked_map(next, target, &second, self.span)?;
                let map = first
                    .then(&second)
                    .map_err(|cause| super::axes::finite_error(self.span, &cause))?;
                Ok(Flow::Value(Value::unpack(PackageValue::List(
                    map.offsets()
                        .iter()
                        .map(|&offset| PackageValue::Integer(offset as i64))
                        .collect(),
                ))))
            }
            (FiniteOp::Tabulate, [_, callback]) => {
                let DslType::Axis(axis) = &arguments[0].ty else {
                    return Ok(Flow::Missing);
                };
                let mut entries = Vec::with_capacity(axis.labels().len());
                let mut remaining = MAX_FAMILY_NODES - 1;
                for offset in 0..axis.labels().len() {
                    let index = Value::unpack(PackageValue::Integer(offset as i64));
                    let Some(value) = self.invoke(callback, vec![index], None)?.ready() else {
                        return Ok(Flow::Missing);
                    };
                    if !value.fits(&mut remaining) {
                        return Err(self.family_budget());
                    }
                    entries.push(value);
                }
                Ok(produced(Value::List(entries)))
            }
            (FiniteOp::Ordinal, [index]) => Ok(Flow::Value(Rc::clone(index))),
            (FiniteOp::DegreeGrid, [family]) => self.degree_grid(family),
            _ => Ok(Flow::Missing),
        }
    }

    fn bounded_family(&self, entries: Vec<Rc<Value<'a>>>) -> Fold<'a> {
        let family = Value::List(entries);
        let mut remaining = MAX_FAMILY_NODES;
        if family.fits(&mut remaining) {
            Ok(produced(family))
        } else {
            Err(self.family_budget())
        }
    }

    fn family_budget(&self) -> CompileDiagnostic {
        CompileDiagnostic::new(
            "dsl.family-budget",
            self.span,
            "indexed family exceeds 4096 value nodes",
        )
    }

    fn degree_grid(&self, family: &Value<'a>) -> Fold<'a> {
        let Value::List(entries) = family else {
            return Ok(Flow::Missing);
        };
        let mut notes = Vec::with_capacity(entries.len());
        for value in entries {
            let Value::Atom(PackageValue::Integer(degree)) = value.as_ref() else {
                return Ok(Flow::Missing);
            };
            let note = match *degree {
                0 => "~".to_owned(),
                -128..=128 => format!("^{degree}"),
                _ => {
                    return Err(CompileDiagnostic::new(
                        "dsl.degree-grid-range",
                        self.span,
                        format!("degree {degree} is outside -128..128"),
                    ));
                }
            };
            notes.push(note);
        }
        let expr = Expr::MiniString {
            source: notes.join(" "),
        };
        Ok(produced(Value::Score(ScoreTerm::new(
            expr,
            entries.len() + 1,
            self.span,
        )?)))
    }

    fn combine_score(
        &mut self,
        left: &'a CoreExpr,
        right: &'a CoreExpr,
        scope: &Scope<'a>,
        make: impl FnOnce(Box<Expr>, Box<Expr>) -> Expr + Clone + 'a,
    ) -> Fold<'a> {
        let first = self.expr(left, scope)?;
        let scope = scope.clone();
        self.then(first, move |reducer, left| {
            let second = reducer.expr(right, &scope)?;
            reducer.then(second, move |reducer, right| {
                let (Value::Score(left), Value::Score(right)) = (left.as_ref(), right.as_ref())
                else {
                    return Ok(Flow::Missing);
                };
                let nodes = 1 + left.nodes + right.nodes;
                let expr = make(
                    Box::new((*left.expr).clone()),
                    Box::new((*right.expr).clone()),
                );
                Ok(produced(Value::Score(ScoreTerm::new(
                    expr,
                    nodes,
                    reducer.span,
                )?)))
            })
        })
    }
}

fn score_argument(ty: &DslType, value: &Value<'_>) -> Option<Expr> {
    match (ty, value) {
        (_, Value::Atom(PackageValue::Integer(value))) => Some(Expr::Number {
            value: *value as f64,
            is_float: false,
            unit: String::new(),
        }),
        (DslType::Symbol, Value::Atom(PackageValue::Text(name))) => {
            Some(Expr::Symbol { name: name.clone() })
        }
        (DslType::Text, Value::Atom(PackageValue::Text(value))) => Some(Expr::StringLit {
            value: value.clone(),
        }),
        (DslType::List(ty), Value::List(items)) => Some(Expr::ListExpr {
            items: items
                .iter()
                .map(|value| score_argument(ty, value))
                .collect::<Option<_>>()?,
        }),
        _ => None,
    }
}

fn bind<'a>(pat: &MatchPattern, value: &Rc<Value<'a>>, scope: &mut Scope<'a>) -> bool {
    match (pat, value.as_ref()) {
        (MatchPattern::Wildcard, _) => true,
        (MatchPattern::Identifier { name }, _) => {
            Rc::make_mut(scope).insert(local_origin(name), Rc::clone(value));
            true
        }
        (MatchPattern::Integer { value }, Value::Atom(PackageValue::Integer(found))) => {
            value == found
        }
        (MatchPattern::StringLit { value }, Value::Atom(PackageValue::Text(found))) => {
            value == found
        }
        (MatchPattern::Symbol { name }, Value::Atom(PackageValue::Text(found))) => name == found,
        (MatchPattern::Symbol { name }, Value::Tagged(found, payload)) => {
            name == found && matches!(payload.as_ref(), Value::Atom(PackageValue::Unit))
        }
        (MatchPattern::Variant { label, payload }, Value::Tagged(found, value)) => {
            label == found && bind(payload, value, scope)
        }
        (MatchPattern::Record { fields }, Value::Record(record)) => fields.iter().all(|field| {
            record
                .get(&field.name)
                .is_some_and(|value| bind(&field.pat, value, scope))
        }),
        (MatchPattern::Tuple { items }, Value::List(values)) if items.len() == values.len() => {
            items
                .iter()
                .zip(values)
                .all(|(item, value)| bind(item, value, scope))
        }
        _ => false,
    }
}

pub(super) fn package_value(
    form: &CoreForm,
    definitions: &BTreeMap<String, CoreExpr>,
    providers: &crate::RuntimeProviders,
    span: Span,
) -> Result<Option<PackageValue>, CompileDiagnostic> {
    let definitions = definitions
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    let mut reducer = Reducer {
        definitions,
        providers,
        fuel: MAX_REDUCTIONS,
        depth: 0,
        span,
    };
    Ok(reducer
        .form(form, &Scope::default())?
        .ready()
        .and_then(|value| value.package()))
}

pub(super) struct LawCheck<'a> {
    pub(super) label: &'a str,
    pub(super) handler_name: &'a str,
    pub(super) span: Span,
    pub(super) handler: &'a CoreExpr,
    pub(super) factory_arity: Option<usize>,
    pub(super) sides: [&'a CoreExpr; 2],
    pub(super) result: &'a DslType,
    pub(super) domains: &'a [Vec<PackageValue>],
    pub(super) cases: usize,
}

pub(super) fn check_effect_law(
    check: &LawCheck<'_>,
    definitions: &BTreeMap<String, CoreExpr>,
    providers: &crate::RuntimeProviders,
) -> Result<(), CompileDiagnostic> {
    let mut reducer = Reducer {
        definitions: definitions
            .iter()
            .map(|(name, expr)| (name.as_str(), expr))
            .collect(),
        providers,
        fuel: MAX_REDUCTIONS,
        depth: 0,
        span: check.span,
    };
    let scope = Scope::default();
    let [left, right] = check.sides;
    let (Some(handler), Some(left), Some(right)) = (
        reducer.expr(check.handler, &scope)?.ready(),
        reducer.expr(left, &scope)?.ready(),
        reducer.expr(right, &scope)?.ready(),
    ) else {
        return Err(incomplete_law(
            check,
            "could not prepare the named definitions",
        ));
    };
    let domains = check
        .domains
        .iter()
        .map(|domain| {
            domain
                .iter()
                .cloned()
                .map(Value::unpack)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut fuel = MAX_REDUCTIONS * 1024;
    for mut index in 0..check.cases {
        let mut arguments = Vec::with_capacity(domains.len());
        for domain in domains.iter().rev() {
            arguments.push(domain[index % domain.len()].clone());
            index /= domain.len();
        }
        arguments.reverse();
        reducer.fuel = MAX_REDUCTIONS;
        let installed = if let Some(arity) = check.factory_arity {
            reducer
                .invoke(&handler, arguments[..arity].to_vec(), None)?
                .ready()
        } else {
            Some(handler.clone())
        };
        let Some(Value::Handlers(layers)) = installed.as_deref() else {
            return Err(incomplete_law(
                check,
                "the factory did not produce a handler stack",
            ));
        };
        let factory_cost = MAX_REDUCTIONS - reducer.fuel;
        let (first, left_cost) = observe_law(&mut reducer, check, &left, &arguments, layers)?;
        let (second, right_cost) = observe_law(&mut reducer, check, &right, &arguments, layers)?;
        fuel = fuel
            .checked_sub(factory_cost + left_cost + right_cost)
            .ok_or_else(|| {
                incomplete_law(check, "the check exhausted its total reduction budget")
            })?;
        if first != second {
            let inputs = arguments
                .iter()
                .filter_map(|arg| arg.package())
                .map(|value| super::canonical_value(&value))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(CompileDiagnostic::new(
                "dsl.effect-law-violation",
                check.span,
                format!(
                    "law `{}` failed using `{}` for ({inputs}): left returned {}, right returned {}",
                    check.label,
                    check.handler_name,
                    super::canonical_value(&first),
                    super::canonical_value(&second),
                ),
            ));
        }
    }
    Ok(())
}

fn observe_law<'a>(
    reducer: &mut Reducer<'a>,
    check: &LawCheck<'_>,
    side: &Value<'a>,
    arguments: &[Item<'a>],
    layers: &[Rc<Handler<'a>>],
) -> Result<(PackageValue, usize), CompileDiagnostic> {
    reducer.fuel = MAX_REDUCTIONS;
    let mut flow = reducer.invoke(side, arguments.to_vec(), None)?;
    // Resumption updates a copy of the installed layer. Both observations
    // start with the same state, even when the first updates it or branches.
    for layer in layers.iter().rev() {
        flow = reducer.handle(flow, layer.clone())?;
    }
    let mut result_nodes = MAX_FAMILY_NODES;
    if let Some(value) = flow.ready()
        && value.fits(&mut result_nodes)
        && let Some(value) = value.package()
        && crate::runtime_providers::matches_value(check.result, &value)
    {
        return Ok((value, MAX_REDUCTIONS - reducer.fuel));
    }
    Err(incomplete_law(
        check,
        "an observation did not produce a closed data result",
    ))
}

pub(super) fn check_lens_laws<'a>(
    name: &str,
    core: &'a CoreExpr,
    span: Span,
    wholes: &[PackageValue],
    parts: &[PackageValue],
    definitions: &'a BTreeMap<String, CoreExpr>,
    providers: &'a crate::RuntimeProviders,
) -> Result<(), CompileDiagnostic> {
    let mut reducer = Reducer {
        definitions: definitions
            .iter()
            .map(|(name, core)| (name.as_str(), core))
            .collect(),
        providers,
        fuel: MAX_REDUCTIONS,
        depth: 0,
        span,
    };
    let fail = |reason: &str| {
        CompileDiagnostic::new(
            "dsl.lens-law-check",
            span,
            format!("cannot check lens `{name}`. {reason}"),
        )
    };
    let Some(lens) = reducer.expr(core, &Scope::default())?.ready() else {
        return Err(fail("the lens did not resolve"));
    };
    let Value::Record(methods) = lens.as_ref() else {
        return Err(fail("the lens did not produce methods"));
    };
    let (Some(get), Some(put)) = (methods.get("get"), methods.get("put")) else {
        return Err(fail("the lens did not produce get and put methods"));
    };
    let mut total_fuel = MAX_REDUCTIONS * 1024;
    let mut invoke = |function: &Value<'a>, args: Vec<Item<'a>>| {
        reducer.fuel = MAX_REDUCTIONS;
        let mut remaining = MAX_FAMILY_NODES;
        let value = reducer
            .invoke(function, args, None)?
            .ready()
            .filter(|value| value.fits(&mut remaining))
            .ok_or_else(|| fail("a law observation did not reduce to a bounded value"))?;
        total_fuel = total_fuel
            .checked_sub(MAX_REDUCTIONS - reducer.fuel)
            .ok_or_else(|| fail("the check exceeded its reduction budget"))?;
        Ok::<_, CompileDiagnostic>(value)
    };
    let compare = |found: &Value<'_>, expected: &PackageValue, law, assignment: &str| {
        let found = found
            .package()
            .ok_or_else(|| fail("the observed value is not comparable data"))?;
        if found == *expected {
            return Ok(());
        }
        Err(CompileDiagnostic::new(
            "dsl.lens-law-violation",
            span,
            format!(
                "lens `{name}` failed {law} for {assignment}. Expected {}, found {}",
                super::canonical_value(expected),
                super::canonical_value(&found),
            ),
        ))
    };
    let part_values = parts.iter().cloned().map(Value::unpack).collect::<Vec<_>>();
    if part_values.iter().any(|part| {
        let mut remaining = MAX_FAMILY_NODES;
        !part.fits(&mut remaining)
    }) {
        return Err(fail("law inputs exceed the structural value budget"));
    }
    for (whole_index, whole) in wholes.iter().enumerate() {
        let source = Value::unpack(whole.clone());
        let mut remaining = MAX_FAMILY_NODES;
        if !source.fits(&mut remaining) {
            return Err(fail("law inputs exceed the structural value budget"));
        }
        let current = invoke(get, vec![source.clone()])?;
        let restored = invoke(put, vec![source.clone(), current])?;
        if restored.package().as_ref() != Some(whole) {
            compare(
                &restored,
                whole,
                "GetPut",
                &format!("whole {}", whole_index + 1),
            )?;
        }
        let mut single_writes = Vec::with_capacity(parts.len());
        for (index, (replacement, expected)) in part_values.iter().zip(parts).enumerate() {
            let updated = invoke(put, vec![source.clone(), replacement.clone()])?;
            let read_back = invoke(get, vec![updated.clone()])?;
            if read_back.package().as_ref() != Some(expected) {
                compare(
                    &read_back,
                    expected,
                    "PutGet",
                    &format!("whole {}, part {}", whole_index + 1, index + 1),
                )?;
            }
            let data = updated
                .package()
                .ok_or_else(|| fail("the updated whole is not comparable data"))?;
            single_writes.push((updated, data));
        }
        for (first, (updated, _)) in single_writes.iter().enumerate() {
            for (second, (replacement, (_, once))) in
                part_values.iter().zip(&single_writes).enumerate()
            {
                let twice = invoke(put, vec![updated.clone(), replacement.clone()])?;
                if twice.package().as_ref() != Some(once) {
                    compare(
                        &twice,
                        once,
                        "PutPut",
                        &format!(
                            "whole {}, parts {} then {}",
                            whole_index + 1,
                            first + 1,
                            second + 1
                        ),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn incomplete_law(check: &LawCheck<'_>, reason: &str) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.effect-law-incomplete",
        check.span,
        format!(
            "could not check `{}` using `{}`: {reason}",
            check.label, check.handler_name
        ),
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "a finite macro and its reduction environment"
)]
pub(super) fn prepare_performance_macro(
    name: &str,
    function: &CoreExpr,
    gestures: &[String],
    lanes: Vec<String>,
    domain: &[PackageValue],
    stateful: bool,
    span: Span,
    definitions: &BTreeMap<String, CoreExpr>,
    providers: &crate::RuntimeProviders,
) -> Result<super::PerformanceMacroTable, CompileDiagnostic> {
    let (mut reducer, callee) = midi_reducer(function, name, span, definitions, providers)?;
    let states: Vec<_> = domain.iter().cloned().map(Value::unpack).collect();
    let mut tables = BTreeMap::new();
    let mut remaining = MAX_REDUCTIONS * 2048;
    for gesture in gestures {
        let tag = Rc::new(Value::Tagged(
            gesture.clone(),
            Value::unpack(PackageValue::Unit),
        ));
        let mut table = Vec::with_capacity(states.len() * 128 * (lanes.len() + 1));
        for (state, initial) in states.iter().enumerate() {
            for cc in 0..128 {
                let invalid = |reason: &str| {
                    CompileDiagnostic::new(
                        "dsl.performance-step",
                        span,
                        format!(
                            "macro `{name}`, gesture :{gesture}, state {state}, CC {cc}: {reason}"
                        ),
                    )
                };
                reducer.fuel = MAX_REDUCTIONS;
                let mut arguments = Vec::with_capacity(3);
                if stateful {
                    arguments.push(initial.clone());
                }
                arguments.push(tag.clone());
                arguments.push(Value::unpack(PackageValue::Integer(cc)));
                let Some(result) = reducer.invoke(&callee, arguments, None)?.ready() else {
                    return Err(invalid("the step did not produce a closed result"));
                };
                let (record, next) = if stateful {
                    let Value::List(items) = result.as_ref() else {
                        return Err(invalid("expected (outputs, next state)"));
                    };
                    let [record, next] = items.as_slice() else {
                        return Err(invalid("expected (outputs, next state)"));
                    };
                    let next = next
                        .package()
                        .and_then(|next| domain.iter().position(|value| *value == next))
                        .ok_or_else(|| invalid("next state is outside the declared domain"))?;
                    (record.as_ref(), next)
                } else {
                    (result.as_ref(), 0)
                };
                let Value::Record(outputs) = record else {
                    return Err(invalid("expected named outputs"));
                };
                table.push(next as u8);
                for lane in &lanes {
                    let byte = outputs
                        .get(lane)
                        .and_then(|value| cc_byte(value))
                        .ok_or_else(|| {
                            invalid(&format!("lane `{lane}` needs an Integer from 0 to 127"))
                        })?;
                    table.push(byte);
                }
                remaining = remaining
                    .checked_sub(MAX_REDUCTIONS - reducer.fuel)
                    .ok_or_else(|| invalid("step exceeded the total reduction budget"))?;
            }
        }
        tables.insert(gesture.clone(), table);
    }
    Ok(super::PerformanceMacroTable {
        state_count: states.len(),
        lanes,
        gestures: tables,
    })
}

pub(super) fn midi_cc_map(
    function: &CoreExpr,
    name: &str,
    span: Span,
    definitions: &BTreeMap<String, CoreExpr>,
    providers: &crate::RuntimeProviders,
) -> Result<[u8; 128], CompileDiagnostic> {
    let (mut reducer, callee) = midi_reducer(function, name, span, definitions, providers)?;
    let mut table = [0; 128];
    for (input, slot) in table.iter_mut().enumerate() {
        let value = invoke_midi(&mut reducer, &callee, &[input])?;
        let Some(output) = value.as_deref().and_then(cc_byte) else {
            let found = value.and_then(|value| value.package());
            return Err(CompileDiagnostic::new(
                "dsl.midi-mapping-value",
                span,
                format!(
                    "MIDI mapping `{name}` must return an integer from 0 to 127 for input {input}, found {found:?}"
                ),
            ));
        };
        *slot = output;
    }
    Ok(table)
}

pub(super) fn midi_cc_transitions(
    function: &CoreExpr,
    name: &str,
    span: Span,
    definitions: &BTreeMap<String, CoreExpr>,
    providers: &crate::RuntimeProviders,
) -> Result<Vec<u8>, CompileDiagnostic> {
    use crate::schedule::{MIDI_CC_TRANSITION_BYTES, MIDI_CC_VALUES};

    let (mut reducer, callee) = midi_reducer(function, name, span, definitions, providers)?;
    let mut table = Vec::with_capacity(MIDI_CC_TRANSITION_BYTES);
    // In addition to the per-input bound, cap the work for the entire table.
    let mut budget = MAX_REDUCTIONS * 1024;
    for state in 0..MIDI_CC_VALUES {
        for input in 0..MIDI_CC_VALUES {
            let value = invoke_midi(&mut reducer, &callee, &[state, input])?;
            budget = budget.checked_sub(MAX_REDUCTIONS - reducer.fuel).ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.midi-mapping-budget",
                    span,
                    format!("MIDI mapping `{name}` exceeded the transition-table preparation budget at state {state}, input {input}"),
                )
            })?;
            let pair = value.as_deref().and_then(|value| {
                let Value::List(items) = value else {
                    return None;
                };
                let [output, next] = items.as_slice() else {
                    return None;
                };
                Some([cc_byte(output)?, cc_byte(next)?])
            });
            let Some(pair) = pair else {
                let found = value.and_then(|value| value.package());
                return Err(CompileDiagnostic::new(
                    "dsl.midi-mapping-value",
                    span,
                    format!(
                        "MIDI mapping `{name}` must return (output, next state) in 0..127 for state {state}, input {input}, found {found:?}"
                    ),
                ));
            };
            table.extend(pair);
        }
    }
    Ok(table)
}

fn midi_reducer<'a>(
    function: &'a CoreExpr,
    name: &str,
    span: Span,
    definitions: &'a BTreeMap<String, CoreExpr>,
    providers: &'a crate::RuntimeProviders,
) -> Result<(Reducer<'a>, Item<'a>), CompileDiagnostic> {
    let mut reducer = Reducer {
        definitions: definitions
            .iter()
            .map(|(name, value)| (name.as_str(), value))
            .collect(),
        providers,
        fuel: MAX_REDUCTIONS,
        depth: 0,
        span,
    };
    let Some(callee) = reducer.expr(function, &Scope::default())?.ready() else {
        return Err(CompileDiagnostic::new(
            "dsl.midi-mapping-value",
            span,
            format!("MIDI mapping `{name}` could not be prepared"),
        ));
    };
    Ok((reducer, callee))
}

fn invoke_midi<'a>(
    reducer: &mut Reducer<'a>,
    callee: &Value<'a>,
    input: &[usize],
) -> Result<Option<Item<'a>>, CompileDiagnostic> {
    reducer.fuel = MAX_REDUCTIONS;
    Ok(reducer
        .invoke(
            callee,
            input
                .iter()
                .map(|&value| Value::unpack(PackageValue::Integer(value as i64)))
                .collect(),
            None,
        )?
        .ready())
}

fn cc_byte(value: &Value<'_>) -> Option<u8> {
    match value {
        Value::Atom(PackageValue::Integer(byte @ 0..=127)) => Some(*byte as u8),
        _ => None,
    }
}

pub(crate) fn prepare_score_terms(
    expanded: &super::ExpandedProgram,
    providers: &crate::RuntimeProviders,
) -> Result<BTreeMap<String, ScoreTerm>, CompileDiagnostic> {
    let definitions = expanded
        .definitions
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect::<BTreeMap<_, _>>();
    let mut reducer = Reducer {
        definitions,
        providers,
        fuel: MAX_REDUCTIONS,
        depth: 0,
        span: Span::default(),
    };
    let mut terms = BTreeMap::new();
    for (name, definition) in &expanded.definitions {
        if (name.starts_with('$') && !name.starts_with("$score."))
            || !(definition.ty == DslType::Pattern
                || super::value_forms::is_score_transform(&definition.ty))
        {
            continue;
        }
        reducer.span = definition.span;
        reducer.fuel = MAX_REDUCTIONS;
        match reducer
            .expr(definition, &Scope::default())?
            .ready()
            .as_deref()
        {
            Some(Value::Score(term)) => {
                terms.insert(name.clone(), term.clone());
            }
            _ => {
                return Err(CompileDiagnostic::new(
                    "dsl.incomplete-score-value",
                    definition.span,
                    format!("`{name}` did not reduce to a pattern or transform"),
                ));
            }
        }
    }
    Ok(terms)
}
