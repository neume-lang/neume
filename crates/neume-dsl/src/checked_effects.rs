//! Named operation contracts and checked handler scopes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use neume_package::PackageValue;

use super::{
    CompileDiagnostic, Compiler, CoreExpr, CoreForm, DslType, EffectClass, EffectRow,
    ExpandedProgram, Expr, Program, Span, Stmt, merged_effects, reduce, rows,
};
use crate::ast::{EffectTailAnnotation, KwArg, RouteFilter, RouteTarget, TypeExpr, ValueParam};
use crate::schedule::MIDI_CC_TRANSITION_BYTES;

const MIDI_MAP_PREFIX: &str = "$midi_cc.";
const MIDI_TRANSITIONS_PREFIX: &str = "$midi_cc_state.";
const MAX_RESUMPTIONS: u8 = 16;

pub(super) const fn one_shot() -> u8 {
    1
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes the field by reference"
)]
pub(super) const fn is_one_shot(limit: &u8) -> bool {
    *limit == one_shot()
}

#[derive(Clone)]
pub(super) struct ResumptionType {
    input: DslType,
    answer: DslType,
    state: Option<DslType>,
}

struct HandlerContract<'a> {
    answer: &'a DslType,
    state: Option<&'a DslType>,
    resumes: u8,
}

#[derive(Clone)]
pub(super) struct Operation {
    parameters: Vec<DslType>,
    result: DslType,
    elaborator: Option<String>,
}

impl Operation {
    fn function_type(&self) -> DslType {
        DslType::Function {
            parameters: self.parameters.clone(),
            result: Box::new(self.result.clone()),
            row: EffectRow::default(),
        }
    }
}

pub(super) type Interfaces = BTreeMap<String, BTreeMap<String, Operation>>;

pub(super) const SCOPED_INSTANCE_PREFIX: &str = "$instance.";
const INSTANCE_PARAMETER_PREFIX: &str = "$instance_parameter.";
pub(crate) const MAX_HANDLER_LAYERS: usize = 64;

pub(super) fn dynamic_instance(identity: &str) -> bool {
    identity.starts_with(SCOPED_INSTANCE_PREFIX) || identity.starts_with(INSTANCE_PARAMETER_PREFIX)
}

pub(super) fn instance_label(identity: &str) -> &str {
    if dynamic_instance(identity) {
        identity.rsplit('.').next().unwrap_or(identity)
    } else {
        identity
    }
}

#[derive(Clone)]
pub(super) struct ScopedInstance {
    pub(super) identity: String,
    pub(super) interface: String,
}

struct HandlerSettings {
    state: Option<CoreExpr>,
    resumes: u8,
    forward: BTreeSet<String>,
}

pub(crate) fn has_checked_declaration(statement: &Stmt) -> bool {
    match statement {
        Stmt::EffectDecl { .. }
        | Stmt::PerformanceMacroDecl { .. }
        | Stmt::PerformanceRouteDecl { .. }
        | Stmt::EffectLawDecl { .. }
        | Stmt::HandlerLawCheck { .. }
        | Stmt::LensLawCheck { .. }
        | Stmt::TypeSignatureDecl {
            effects: Some(_), ..
        }
        | Stmt::RouteDecl {
            mapping: Some(_), ..
        }
        | Stmt::RouteDecl {
            target: RouteTarget::SceneBank { .. },
            ..
        } => true,
        Stmt::ModuleDecl { body, .. } => body.iter().any(has_checked_declaration),
        _ => false,
    }
}

pub(super) fn require_handled(core: &CoreExpr, position: &str) -> Result<(), CompileDiagnostic> {
    require_empty(&EffectRow::from_effects(&core.effects), core.span, position)
}

fn require_empty(row: &EffectRow, span: Span, position: &str) -> Result<(), CompileDiagnostic> {
    if row.is_empty() {
        return Ok(());
    }
    Err(CompileDiagnostic::new(
        "dsl.unhandled-effects",
        span,
        format!("{position} leaves effects {row} unhandled"),
    )
    .with_remediation("call the effectful definition inside a handle(...) expression"))
}

fn accepts(expected: &DslType, actual: &DslType) -> bool {
    rows::closed(actual) && rows::types_compatible(expected, actual)
}

impl Compiler<'_> {
    fn effect_instance(&self, name: &str) -> Option<(&str, &BTreeMap<String, Operation>)> {
        if let Some(local) = self.scoped_instances.get(name) {
            return Some((&local.identity, &self.checked_effects[&local.interface]));
        }
        self.checked_effects
            .get_key_value(name)
            .map(|(name, operations)| (name.as_str(), operations))
    }

    pub(super) fn instance_parameters(
        &mut self,
        parameters: &[ValueParam],
    ) -> Result<BTreeMap<String, ScopedInstance>, CompileDiagnostic> {
        let mut instances = BTreeMap::new();
        for parameter in parameters {
            let Some(annotation) = parameter
                .annotation
                .as_ref()
                .filter(|ty| ty.path.as_slice() == ["Instance"] && !ty.arguments.is_empty())
            else {
                continue;
            };
            let [interface] = annotation.arguments.as_slice() else {
                return Err(instance_parameter(annotation.span));
            };
            let [name] = interface.path.as_slice() else {
                return Err(instance_parameter(annotation.span));
            };
            if !interface.arguments.is_empty()
                || interface.row.is_some()
                || interface.variant.is_some()
                || interface.effects.is_some()
                || annotation.effects.is_some()
            {
                return Err(instance_parameter(annotation.span));
            }
            if !self.checked_effects.contains_key(name) {
                return Err(unknown_interface(name, annotation.span));
            }
            let identity = format!(
                "{INSTANCE_PARAMETER_PREFIX}{}.{}",
                self.next_effect_instance, parameter.name
            );
            self.next_effect_instance += 1;
            instances.insert(
                parameter.name.clone(),
                ScopedInstance {
                    identity,
                    interface: name.clone(),
                },
            );
        }
        Ok(instances)
    }

    pub(super) fn instance_reference(
        &mut self,
        source: &Expr,
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if let Expr::Identifier { name, .. } = source
            && let Some((identity, _)) = self.effect_instance(name)
        {
            let identity = identity.to_owned();
            let interface = self
                .scoped_instances
                .get(name)
                .map_or_else(|| name.clone(), |local| local.interface.clone());
            return Ok(self.node(
                span,
                DslType::EffectInstance {
                    interface,
                    identity: identity.clone(),
                },
                BTreeSet::new(),
                CoreForm::InstanceRef(identity),
                None,
            ));
        }
        Err(CompileDiagnostic::new(
            "dsl.effect-instance-argument",
            span,
            "pass a declared or scoped effect instance by name",
        ))
    }

    pub(super) fn compile_scoped_instance(
        &mut self,
        name: &str,
        interface: &str,
        computation: &Expr,
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if !self.checked_effects.contains_key(interface) {
            return Err(unknown_interface(interface, span));
        }
        let identity = format!(
            "{SCOPED_INSTANCE_PREFIX}{}.{name}",
            self.next_effect_instance
        );
        self.next_effect_instance += 1;
        let previous = self.scoped_instances.insert(
            name.to_owned(),
            ScopedInstance {
                identity: identity.clone(),
                interface: interface.to_owned(),
            },
        );
        let body = self.compile_expected(computation, span, expected);
        if let Some(previous) = previous {
            self.scoped_instances.insert(name.to_owned(), previous);
        } else {
            self.scoped_instances.remove(name);
        }
        let body = body?;
        if EffectRow::from_effects(&body.effects).names_instance(&identity)
            || type_mentions(&body.ty, &identity)
        {
            return Err(CompileDiagnostic::new(
                "dsl.effect-instance-escape",
                span,
                format!("scoped effect instance `{name}` escapes its body"),
            )
            .with_remediation(
                "handle all local requests inside with instance before returning a value",
            ));
        }
        let effects = body
            .effects
            .iter()
            .cloned()
            .map(|effect| match effect {
                EffectClass::RowTail { name, mut lacks } => {
                    lacks.remove(&identity);
                    EffectClass::RowTail { name, lacks }
                }
                other => other,
            })
            .collect();
        let ty = body.ty.clone();
        let form = CoreForm::WithInstance {
            instance: identity,
            interface: interface.to_owned(),
            body: Box::new(body),
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    pub(super) fn declare_effects(
        &mut self,
        program: &Program,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) {
        // Computation arguments can name any interface declared in this score.
        for stmt in &program.statements {
            if let Stmt::EffectDecl { instance, .. } = stmt {
                self.checked_effects.entry(instance.clone()).or_default();
            }
        }
        for stmt in &program.statements {
            if let Stmt::ModuleDecl { body, .. } = stmt
                && let Some(nested) = body.iter().find(|inner| has_checked_declaration(inner))
            {
                diagnostics.push(CompileDiagnostic::new(
                    "dsl.effect-declaration-scope",
                    nested.span(),
                    "put effect declarations, law checks, effect rows, and performance routes at the top level",
                ));
            }
            let Stmt::EffectDecl {
                span,
                instance,
                operation,
                parameters,
                result,
                elaborator,
            } = stmt
            else {
                continue;
            };
            let resolve = |source| {
                let ty = self.resolve_type(source)?;
                if !rows::closed(&ty) {
                    return Err(CompileDiagnostic::new(
                        "dsl.effect-operation-type",
                        *span,
                        format!(
                            "operation `{instance}.{operation}` needs a closed type, found `{ty}`"
                        ),
                    ));
                }
                Ok(ty)
            };
            let signature = parameters
                .iter()
                .map(resolve)
                .collect::<Result<Vec<_>, _>>()
                .and_then(|parameters| {
                    Ok(Operation {
                        parameters,
                        result: resolve(result)?,
                        elaborator: elaborator.clone(),
                    })
                });
            match signature {
                Ok(signature) => {
                    use std::collections::btree_map::Entry;
                    let operations = self
                        .checked_effects
                        .get_mut(instance)
                        .expect("effect was declared");
                    if operations.values().next().is_some_and(|existing| {
                        existing.elaborator.is_some() != signature.elaborator.is_some()
                    }) {
                        diagnostics.push(CompileDiagnostic::new(
                            "dsl.effect-elaborator-coverage",
                            *span,
                            format!("give every operation of `{instance}` an elaborator, or use ordinary handlers for the instance"),
                        ));
                    }
                    match operations.entry(operation.clone()) {
                        Entry::Vacant(entry) => {
                            entry.insert(signature);
                        }
                        Entry::Occupied(_) => diagnostics.push(CompileDiagnostic::new(
                            "dsl.duplicate-effect-operation",
                            *span,
                            format!("operation `{instance}.{operation}` is declared twice"),
                        )),
                    }
                }
                Err(error) => diagnostics.push(error),
            }
        }
    }

    pub(super) fn elaborator_signature(&self, name: &str) -> Option<DslType> {
        if self.scope.is_some() {
            return None;
        }
        self.checked_effects
            .values()
            .flat_map(BTreeMap::values)
            .find(|operation| operation.elaborator.as_deref() == Some(name))
            .map(Operation::function_type)
    }

    pub(super) fn validate_elaborators(
        &self,
        program: &Program,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) {
        for stmt in &program.statements {
            if let Stmt::EffectDecl {
                span,
                instance,
                operation,
                elaborator: Some(name),
                ..
            } = stmt
                && let Some(signature) = self
                    .checked_effects
                    .get(instance)
                    .and_then(|ops| ops.get(operation))
                && let Err(error) = self.elaborator_row(name, signature, *span)
            {
                diagnostics.push(error);
            }
        }
    }

    fn elaborator_row(
        &self,
        name: &str,
        signature: &Operation,
        span: Span,
    ) -> Result<&EffectRow, CompileDiagnostic> {
        let core = self.definitions.get(name).ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.effect-elaborator-name",
                span,
                format!("define the top-level function `{name}` before requesting this operation"),
            )
        })?;
        if let DslType::Function {
            parameters,
            result,
            row,
        } = &core.ty
            && *parameters == signature.parameters
            && accepts(&signature.result, result)
            && row.tails.is_empty()
            && core
                .effects
                .iter()
                .all(|effect| *effect == EffectClass::Pure)
        {
            return Ok(row);
        }
        Err(CompileDiagnostic::new(
            "dsl.effect-elaborator-type",
            span,
            format!(
                "elaborator `{name}` needs `{}` with a closed effect row, found `{}`",
                signature.function_type(),
                core.ty
            ),
        ))
    }

    pub(super) fn declare_effect_row(
        &mut self,
        name: &str,
        row: &[String],
        tail: Option<&EffectTailAnnotation>,
        span: Span,
    ) -> Result<(), CompileDiagnostic> {
        let row = self.resolve_effect_row(row, tail, span)?;
        self.effect_rows.insert(name.to_owned(), row);
        Ok(())
    }

    pub(super) fn resolve_effect_row(
        &self,
        row: &[String],
        tail: Option<&EffectTailAnnotation>,
        span: Span,
    ) -> Result<EffectRow, CompileDiagnostic> {
        let identity = |instance: &str| {
            self.effect_instance(instance)
                .map(|(identity, _)| identity.to_owned())
                .ok_or_else(|| {
                    CompileDiagnostic::new(
                        "dsl.unknown-effect-instance",
                        span,
                        format!("no operations declared for effect instance `{instance}`"),
                    )
                })
        };
        let mut declared = BTreeSet::new();
        for instance in row {
            if !declared.insert(identity(instance)?) {
                return Err(CompileDiagnostic::new(
                    "dsl.duplicate-effect-instance",
                    span,
                    format!("effect row repeats `{instance}`"),
                ));
            }
        }
        let mut tails = BTreeMap::new();
        if let Some(tail) = tail {
            let mut lacks = declared.clone();
            for instance in &tail.lacks {
                lacks.insert(identity(instance)?);
            }
            tails.insert(tail.name.clone(), lacks);
        }
        Ok(EffectRow {
            instances: declared,
            tails,
            ..EffectRow::default()
        })
    }

    pub(super) fn check_definition_effects(
        &self,
        name: &str,
        core: &CoreExpr,
        span: Span,
    ) -> Result<(), CompileDiagnostic> {
        require_handled(core, "value definition")?;
        if self.scope.is_none()
            && let Some(declared) = self.effect_rows.get(name)
        {
            let DslType::Function { row: inferred, .. } = &core.ty else {
                return Err(CompileDiagnostic::new(
                    "dsl.effect-row-type",
                    span,
                    "only a function signature can end in an effect row",
                ));
            };
            if declared != inferred {
                return Err(CompileDiagnostic::new(
                    "dsl.effect-row-mismatch",
                    span,
                    format!("`{name}` declares {declared} and requires {inferred}"),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn definition_type_matches(declared: &DslType, actual: &DslType) -> bool {
        if let (
            DslType::Function {
                parameters, result, ..
            },
            DslType::Function { row, .. },
        ) = (declared, actual)
        {
            return rows::types_compatible(
                &DslType::Function {
                    parameters: parameters.clone(),
                    result: result.clone(),
                    row: row.clone(),
                },
                actual,
            );
        }
        rows::types_compatible(declared, actual)
    }

    pub(super) fn compile_request(
        &mut self,
        qualified: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let (instance, operation) = qualified.split_once('.').ok_or_else(|| {
            CompileDiagnostic::new(
                "dsl.effect-request-qualification",
                span,
                "checked requests use perform instance.operation(...)",
            )
        })?;
        let (identity, signature) = self
            .effect_instance(instance)
            .and_then(|(identity, ops)| Some((identity.to_owned(), ops.get(operation)?.clone())))
            .ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.unknown-effect-operation",
                    span,
                    format!("no effect operation `{qualified}` is declared"),
                )
            })?;
        if args.len() != signature.parameters.len() {
            return Err(CompileDiagnostic::new(
                "dsl.effect-operation-arity",
                span,
                format!(
                    "`{qualified}` takes {} arguments, got {}",
                    signature.parameters.len(),
                    args.len()
                ),
            ));
        }
        let mut arguments = Vec::new();
        for (source, expected) in args.iter().zip(&signature.parameters) {
            let argument = self.compile_expected(source, span, Some(expected))?;
            if !accepts(expected, &argument.ty) {
                return Err(CompileDiagnostic::new(
                    "dsl.effect-argument-type",
                    argument.span,
                    format!(
                        "argument to `{qualified}` needs `{expected}`, found `{}`",
                        argument.ty
                    ),
                ));
            }
            arguments.push(argument);
        }
        let mut effects = merged_effects(&arguments);
        if let Some(elaborator) = &signature.elaborator {
            effects.extend(
                self.elaborator_row(elaborator, &signature, span)?
                    .clone()
                    .into_effects(),
            );
            let form = CoreForm::Call {
                function: elaborator.clone(),
                arguments,
                visible: None,
            };
            let value = self.fold_form(&form, span)?;
            return Ok(self.node(span, signature.result, effects, form, value));
        }
        effects.insert(EffectClass::Operation(identity.clone()));
        Ok(self.node(
            span,
            signature.result,
            effects,
            CoreForm::Perform {
                instance: identity,
                operation: operation.to_owned(),
                arguments,
            },
            None,
        ))
    }

    pub(super) fn compile_handler(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [source, computation] = args else {
            return Err(CompileDiagnostic::new(
                "dsl.handler-shape",
                span,
                "write handle(handler, computation) or handle(instance, computation, operation=fn(args) => value)",
            ));
        };
        if let Expr::Identifier { name: instance, .. } = source
            && (!kwargs.is_empty()
                || (self.effect_instance(instance).is_some()
                    && !self.bindings.contains_key(instance)))
        {
            let identity = self
                .effect_instance(instance)
                .ok_or_else(|| unknown_instance(instance, span))?
                .0
                .to_owned();
            let clauses = self.compile_clauses(instance, kwargs, &BTreeSet::new(), span, None)?;
            let body = self.compile_expected(computation, span, expected)?;
            let mut effects = residual(body.effects.clone(), &identity, true);
            let clause_effects = clause_effects(&clauses);
            let visible =
                super::visible_instances(&EffectRow::from_effects(&clause_effects), span)?;
            effects.extend(clause_effects);
            let ty = body.ty.clone();
            let form = CoreForm::Handle {
                instance: identity,
                clauses,
                body: Box::new(body),
                visible,
            };
            let value = self.fold_form(&form, span)?;
            return Ok(self.node(span, ty, effects, form, value));
        }
        if !kwargs.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.handler-shape",
                span,
                "give clauses to handler(...) before installing it",
            ));
        }
        let handler = self.compile_expr(source, span)?;
        let Some(layers) = handler_layers(&handler.ty) else {
            return Err(CompileDiagnostic::new(
                "dsl.handler-type",
                handler.span,
                format!(
                    "handle needs a handler or handler stack, found `{}`",
                    handler.ty
                ),
            ));
        };
        let answer = layers.iter().rev().find_map(handler_answer);
        let body = self.compile_expected(computation, span, answer.or(expected))?;
        let mut ty = body.ty.clone();
        let mut effects = body.effects.clone();
        let mut visible = Vec::new();
        for layer in layers.iter().rev() {
            let DslType::Handler {
                instance,
                answer,
                row,
                forward,
            } = layer
            else {
                unreachable!("stacks contain individual handler types");
            };
            if let Some(answer) = answer {
                check_handler_answer(answer, &ty, body.span)?;
                ty.clone_from(answer);
            }
            effects = residual(effects, instance, forward.is_empty());
            visible.push(super::visible_instances(row, handler.span)?);
            effects.extend(row.clone().into_effects());
        }
        if visible.iter().all(Option::is_none) {
            visible.clear();
        } else {
            visible.reverse();
        }
        effects.extend(handler.effects.iter().cloned());
        let form = CoreForm::HandleWith {
            handler: Box::new(handler),
            body: Box::new(body),
            visible,
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    pub(super) fn compile_mask(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
        expected: Option<&DslType>,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [Expr::Identifier { name, .. }, computation] = args else {
            return Err(mask_shape(span));
        };
        if !kwargs.is_empty() {
            return Err(mask_shape(span));
        }
        let instance = self
            .effect_instance(name)
            .ok_or_else(|| unknown_instance(name, span))?
            .0
            .to_owned();
        let body = self.compile_expected(computation, span, expected)?;
        if EffectRow::from_effects(&body.effects).tail_may_contain(&instance) {
            return Err(CompileDiagnostic::new(
                "dsl.mask-open-row",
                span,
                format!("mask needs a known row for `{name}`"),
            )
            .with_remediation(
                "name the instance in the callback's effect row or declare that the tail lacks it",
            ));
        }
        let effects = body
            .effects
            .iter()
            .cloned()
            .map(|effect| match effect {
                EffectClass::Operation(name) if name == instance => {
                    Ok(EffectClass::MaskedOperation {
                        instance: name,
                        layers: 1,
                    })
                }
                EffectClass::MaskedOperation {
                    instance: name,
                    layers,
                } if name == instance => {
                    let layers = layers.checked_add(1).ok_or_else(|| mask_depth(span))?;
                    Ok(EffectClass::MaskedOperation {
                        instance: name,
                        layers,
                    })
                }
                other => Ok(other),
            })
            .collect::<Result<_, _>>()?;
        let ty = body.ty.clone();
        let form = CoreForm::Mask {
            instance,
            body: Box::new(body),
        };
        let value = self.fold_form(&form, span)?;
        Ok(self.node(span, ty, effects, form, value))
    }

    pub(super) fn compile_handler_stack(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        if args.len() < 2 || !kwargs.is_empty() {
            return Err(CompileDiagnostic::new(
                "dsl.handler-composition-shape",
                span,
                "write compose_handlers(outer, inner) with two or more positional layers",
            ));
        }
        let mut operands = Vec::new();
        let mut layers = Vec::new();
        for source in args {
            let operand = self.compile_expr(source, span)?;
            let Some(types) = handler_layers(&operand.ty) else {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-type",
                    operand.span,
                    format!(
                        "expected a handler or handler stack, found `{}`",
                        operand.ty
                    ),
                ));
            };
            if layers.len() + types.len() > MAX_HANDLER_LAYERS {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-composition-budget",
                    span,
                    format!("a stack can contain up to {MAX_HANDLER_LAYERS} handler layers"),
                ));
            }
            layers.extend_from_slice(types);
            operands.push(operand);
        }
        let mut inner = None;
        for answer in layers.iter().rev().filter_map(handler_answer) {
            if let Some(inner) = inner {
                check_handler_answer(answer, inner, span)?;
            }
            inner = Some(answer);
        }
        let effects = merged_effects(&operands);
        Ok(self.node(
            span,
            DslType::HandlerStack(layers),
            effects,
            CoreForm::ComposeHandlers(operands),
            None,
        ))
    }

    pub(super) fn compile_handler_value(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [Expr::Identifier { name: instance, .. }, rest @ ..] = args else {
            return Err(CompileDiagnostic::new(
                "dsl.handler-shape",
                span,
                "write handler(instance, operation=fn(args) => resume(value))",
            ));
        };
        let identity = self
            .effect_instance(instance)
            .ok_or_else(|| unknown_instance(instance, span))?
            .0
            .to_owned();
        let (settings, rest) = match rest.split_last() {
            Some((Expr::RecordExpr { name, fields, .. }, rest)) if name.is_empty() => {
                (fields.as_slice(), rest)
            }
            _ => (&[][..], rest),
        };
        let answer = match rest {
            [] => None,
            [ty] => {
                let path = super::expression_path(ty).ok_or_else(|| {
                    CompileDiagnostic::new(
                        "dsl.handler-answer-type",
                        span,
                        "give the handler a named answer type such as Integer or Pattern",
                    )
                })?;
                let ty = self.resolve_type(&TypeExpr {
                    span,
                    path,
                    arguments: Vec::new(),
                    row: None,
                    variant: None,
                    effects: None,
                })?;
                if !rows::closed(&ty) {
                    return Err(CompileDiagnostic::new(
                        "dsl.handler-answer-type",
                        span,
                        format!("handler answer type `{ty}` must be closed"),
                    ));
                }
                Some(Box::new(ty))
            }
            _ => {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-shape",
                    span,
                    "handler takes an instance, an optional answer type, and optional settings in braces",
                ));
            }
        };
        let HandlerSettings {
            state,
            resumes,
            forward,
        } = self.compile_handler_settings(settings, span)?;
        let opaque = DslType::HandlerAnswer;
        let contract = HandlerContract {
            answer: answer.as_deref().unwrap_or(&opaque),
            state: state.as_ref().map(|initial| &initial.ty),
            resumes,
        };
        let clauses = self.compile_clauses(instance, kwargs, &forward, span, Some(&contract))?;
        let effects = clause_effects(&clauses);
        if effects.iter().any(|effect| {
            !matches!(
                effect,
                EffectClass::Pure
                    | EffectClass::Operation(_)
                    | EffectClass::MaskedOperation { .. }
                    | EffectClass::RowTail { .. }
            )
        }) {
            return Err(CompileDiagnostic::new(
                "dsl.handler-stage",
                span,
                "reusable clauses must reduce during score preparation",
            ));
        }
        let ty = DslType::Handler {
            instance: identity.clone(),
            answer,
            row: EffectRow::from_effects(&effects),
            forward: forward.clone(),
        };
        let form = CoreForm::HandlerValue {
            instance: identity,
            clauses,
            state: state.map(Box::new),
            resumes,
            forward,
        };
        Ok(self.node(span, ty, BTreeSet::new(), form, None))
    }

    pub(super) fn compile_foreign_handler(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let [
            Expr::Identifier { name, .. },
            Expr::StringLit { value: provider },
            Expr::StringLit { value: handler },
        ] = args
        else {
            return Err(foreign_handler_shape(span));
        };
        if !kwargs.is_empty() {
            return Err(foreign_handler_shape(span));
        }
        let parse_key = |value: &str| {
            neume_package::StableKey::new(value).map_err(|error| {
                CompileDiagnostic::new(
                    "dsl.foreign-handler-key",
                    span,
                    format!("invalid foreign handler key `{value}`: {error}"),
                )
            })
        };
        let provider = parse_key(provider)?;
        let handler = parse_key(handler)?;
        let (instance, operations) = self
            .effect_instance(name)
            .ok_or_else(|| unknown_instance(name, span))?;
        if operations
            .values()
            .any(|operation| operation.elaborator.is_some())
        {
            return Err(CompileDiagnostic::new(
                "dsl.elaborated-instance-handler",
                span,
                format!("`{name}` uses elaborators at its request sites"),
            ));
        }
        let binding = self
            .providers
            .get(&provider, &handler)
            .ok_or_else(|| missing_provider(&provider, &handler, span))?;
        if !operations.keys().eq(binding.operations.keys()) {
            let required = operations.keys().cloned().collect::<Vec<_>>().join(", ");
            let offered = binding
                .operations
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            return Err(CompileDiagnostic::new(
                "dsl.foreign-handler-coverage",
                span,
                format!(
                    "`{name}` requires [{required}], provider `{provider}` handler `{handler}` supplies [{offered}]"
                ),
            ));
        }
        for (operation, signature) in operations {
            let offered = &binding.operations[operation];
            if offered.parameters != signature.parameters || offered.result != signature.result {
                return Err(CompileDiagnostic::new(
                    "dsl.foreign-handler-signature",
                    span,
                    format!(
                        "`{name}.{operation}` needs `{}` from `{provider}` handler `{handler}`, found `{offered}`",
                        signature.function_type()
                    ),
                ));
            }
        }
        let instance = instance.to_owned();
        let operations = operations.clone();
        let clauses = operations
            .into_iter()
            .map(|(operation, signature)| {
                let clause = self.foreign_clause(&provider, &handler, &operation, signature, span);
                (operation, clause)
            })
            .collect();
        let ty = DslType::Handler {
            instance: instance.clone(),
            answer: None,
            row: EffectRow::default(),
            forward: BTreeSet::new(),
        };
        let form = CoreForm::HandlerValue {
            instance,
            clauses,
            state: None,
            resumes: one_shot(),
            forward: BTreeSet::new(),
        };
        Ok(self.node(span, ty, BTreeSet::new(), form, None))
    }

    fn foreign_clause(
        &mut self,
        provider: &neume_package::StableKey,
        handler: &neume_package::StableKey,
        operation: &str,
        signature: Operation,
        span: Span,
    ) -> CoreExpr {
        let ty = DslType::Function {
            parameters: signature.parameters.clone(),
            result: Box::new(DslType::HandlerAnswer),
            row: EffectRow::default(),
        };
        let parameters = signature
            .parameters
            .into_iter()
            .enumerate()
            .map(|(index, ty)| (format!("$foreign_arg{index}"), ty))
            .collect::<Vec<_>>();
        let arguments = parameters
            .iter()
            .map(|(name, ty)| {
                self.node(
                    span,
                    ty.clone(),
                    BTreeSet::new(),
                    CoreForm::Reference(super::local_origin(name)),
                    None,
                )
            })
            .collect();
        let call = self.node(
            span,
            signature.result.clone(),
            BTreeSet::new(),
            CoreForm::ForeignCall {
                provider: provider.clone(),
                handler: handler.clone(),
                operation: operation.to_owned(),
                result: signature.result,
                arguments,
            },
            None,
        );
        let body = self.node(
            span,
            DslType::HandlerAnswer,
            BTreeSet::new(),
            CoreForm::Resume(Box::new(call)),
            None,
        );
        self.node(
            span,
            ty,
            BTreeSet::new(),
            CoreForm::Function {
                parameters,
                body: Box::new(body),
            },
            None,
        )
    }

    fn compile_handler_settings(
        &mut self,
        settings: &[KwArg],
        span: Span,
    ) -> Result<HandlerSettings, CompileDiagnostic> {
        let mut keys = BTreeSet::new();
        let mut state = None;
        let mut resumes = one_shot();
        let mut forward = BTreeSet::new();
        for setting in settings {
            if !keys.insert(&setting.key) {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-settings",
                    span,
                    format!("handler repeats setting `{}`", setting.key),
                ));
            }
            match setting.key.as_str() {
                "state" => {
                    let initial = self.compile_expr(&setting.value, span)?;
                    if !state_type(&initial.ty)
                        || initial
                            .effects
                            .iter()
                            .any(|effect| *effect != EffectClass::Pure)
                    {
                        return Err(CompileDiagnostic::new(
                            "dsl.handler-state-type",
                            initial.span,
                            "handler state must be a closed, pure data value",
                        ));
                    }
                    state = Some(initial);
                }
                "resumes" => {
                    let Expr::Number {
                        value,
                        is_float: false,
                        unit,
                    } = &setting.value
                    else {
                        return Err(resumption_limit(span));
                    };
                    if !unit.is_empty() || !(0.0..=f64::from(MAX_RESUMPTIONS)).contains(value) {
                        return Err(resumption_limit(span));
                    }
                    resumes = *value as u8;
                }
                "forward" => {
                    let Expr::ListExpr { items } = &setting.value else {
                        return Err(forward_syntax(span));
                    };
                    for item in items {
                        let Expr::Symbol { name } = item else {
                            return Err(forward_syntax(span));
                        };
                        if !forward.insert(name.clone()) {
                            return Err(CompileDiagnostic::new(
                                "dsl.duplicate-handler-forward",
                                span,
                                format!("handler forwards `{name}` twice"),
                            ));
                        }
                    }
                }
                other => {
                    return Err(CompileDiagnostic::new(
                        "dsl.handler-settings",
                        span,
                        format!("unknown handler setting `{other}`"),
                    ));
                }
            }
        }
        Ok(HandlerSettings {
            state,
            resumes,
            forward,
        })
    }

    fn compile_clauses(
        &mut self,
        instance: &str,
        kwargs: &[KwArg],
        forward: &BTreeSet<String>,
        span: Span,
        handler: Option<&HandlerContract<'_>>,
    ) -> Result<BTreeMap<String, CoreExpr>, CompileDiagnostic> {
        let (_, operations) = self
            .effect_instance(instance)
            .ok_or_else(|| unknown_instance(instance, span))?;
        if operations
            .values()
            .any(|operation| operation.elaborator.is_some())
        {
            return Err(CompileDiagnostic::new(
                "dsl.elaborated-instance-handler",
                span,
                format!("`{instance}` uses elaborators at its request sites"),
            )
            .with_remediation("install handlers for the effects introduced by its elaborators"));
        }
        let operations = operations.clone();
        if let Some(name) = forward.iter().find(|name| !operations.contains_key(*name)) {
            return Err(CompileDiagnostic::new(
                "dsl.unknown-handler-forward",
                span,
                format!("instance `{instance}` has no operation `{name}` to forward"),
            ));
        }
        let mut clauses = BTreeMap::new();
        for clause in kwargs {
            let name = &clause.key;
            if forward.contains(name) {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-forward-overlap",
                    span,
                    format!("handler implements and forwards `{name}`"),
                ));
            }
            let operation = operations.get(name).ok_or_else(|| {
                CompileDiagnostic::new(
                    "dsl.unknown-handler-clause",
                    span,
                    format!("instance `{instance}` has no operation `{name}`"),
                )
            })?;
            if clauses.contains_key(name) {
                return Err(CompileDiagnostic::new(
                    "dsl.duplicate-handler-clause",
                    span,
                    format!("handler repeats clause `{name}`"),
                ));
            }
            let result = handler.map_or(&operation.result, |handler| handler.answer);
            let parameters = handler
                .and_then(|handler| handler.state)
                .into_iter()
                .chain(&operation.parameters)
                .cloned()
                .collect::<Vec<_>>();
            let contract = DslType::Function {
                parameters: parameters.clone(),
                result: Box::new(result.clone()),
                row: EffectRow::default(),
            };
            let previous = self.resumption.take();
            self.resumption = handler.map(|handler| ResumptionType {
                input: operation.result.clone(),
                answer: handler.answer.clone(),
                state: handler.state.cloned(),
            });
            let implementation = match &clause.value {
                Expr::Lambda { params, body, span } => {
                    if let Some(handler) = handler
                        && resumption_count(body) > usize::from(handler.resumes)
                    {
                        Err(CompileDiagnostic::new(
                            "dsl.resumption-count",
                            *span,
                            format!(
                                "clause `{name}` can resume at most {} time(s) on each path",
                                handler.resumes
                            ),
                        ))
                    } else {
                        self.compile_function(params, body, *span, Some(&contract))
                    }
                }
                value if handler.is_none() => self.compile_expected(value, span, Some(&contract)),
                _ => Err(CompileDiagnostic::new(
                    "dsl.handler-clause-type",
                    span,
                    "a reusable handler clause needs an inline fn",
                )),
            };
            self.resumption = previous;
            let implementation = implementation?;
            if !matches!(&implementation.ty, DslType::Function { parameters: actual, result: found, .. }
                if *actual == parameters && (if rows::closed(result) { accepts(result, found) } else { found.as_ref() == result }))
            {
                return Err(CompileDiagnostic::new(
                    "dsl.handler-clause-type",
                    implementation.span,
                    format!(
                        "clause `{name}` needs `{contract}`, found `{}`",
                        implementation.ty
                    ),
                ));
            }
            clauses.insert(name.clone(), implementation);
        }
        if let Some(missing) = operations
            .keys()
            .find(|name| !clauses.contains_key(*name) && !forward.contains(*name))
        {
            return Err(CompileDiagnostic::new(
                "dsl.missing-handler-clause",
                span,
                format!(
                    "handler for `{instance}` needs a clause or explicit forwarding for `{missing}`"
                ),
            ));
        }
        Ok(clauses)
    }

    pub(super) fn compile_resume(
        &mut self,
        args: &[Expr],
        kwargs: &[KwArg],
        span: Span,
    ) -> Result<CoreExpr, CompileDiagnostic> {
        let Some(ResumptionType {
            input,
            answer,
            state,
        }) = self.resumption.clone()
        else {
            return Err(CompileDiagnostic::new(
                "dsl.resumption-scope",
                span,
                "resume is available inside a reusable handler clause",
            ));
        };
        let [source, rest @ ..] = args else {
            return Err(CompileDiagnostic::new(
                "dsl.resumption-arity",
                span,
                "resume takes an operation result and optionally the next handler state",
            ));
        };
        if !kwargs.is_empty() || rest.len() > 1 {
            return Err(CompileDiagnostic::new(
                "dsl.resumption-arity",
                span,
                "resume takes positional arguments: the operation result and optionally the next handler state",
            ));
        }
        let value = self.compile_expected(source, span, Some(&input))?;
        if !accepts(&input, &value.ty) {
            return Err(CompileDiagnostic::new(
                "dsl.resumption-type",
                value.span,
                format!("resume needs `{input}`, found `{}`", value.ty),
            ));
        }
        let mut effects = value.effects.clone();
        let form = if let [replacement] = rest {
            let Some(state) = state else {
                return Err(CompileDiagnostic::new(
                    "dsl.resumption-state",
                    span,
                    "only a stateful handler can replace its state",
                ));
            };
            let replacement = self.compile_expected(replacement, span, Some(&state))?;
            if !accepts(&state, &replacement.ty) {
                return Err(CompileDiagnostic::new(
                    "dsl.resumption-state",
                    replacement.span,
                    format!(
                        "resume needs handler state `{state}`, found `{}`",
                        replacement.ty
                    ),
                ));
            }
            effects.extend(replacement.effects.iter().cloned());
            CoreForm::ResumeWith {
                value: Box::new(value),
                state: Box::new(replacement),
            }
        } else {
            CoreForm::Resume(Box::new(value))
        };
        Ok(self.node(span, answer, effects, form, None))
    }

    pub(super) fn compile_midi_routes(
        &mut self,
        program: &Program,
        definitions: &mut Vec<(String, CoreExpr)>,
        diagnostics: &mut Vec<CompileDiagnostic>,
    ) {
        let mut seen = BTreeSet::new();
        for stmt in &program.statements {
            let Stmt::RouteDecl {
                span,
                filter,
                target,
                mapping,
                ..
            } = stmt
            else {
                continue;
            };
            let Some(name) = mapping else {
                if matches!(target, RouteTarget::SceneBank { .. }) {
                    diagnostics.push(CompileDiagnostic::new(
                        "dsl.midi-mapping-route",
                        *span,
                        "a scene bank needs a using mapping",
                    ));
                }
                continue;
            };
            if !matches!(
                filter,
                RouteFilter::Cc {
                    number: 0..=127,
                    ..
                }
            ) || !matches!(
                target,
                RouteTarget::Param { .. } | RouteTarget::SceneBank { .. }
            ) {
                diagnostics.push(CompileDiagnostic::new(
                    "dsl.midi-mapping-route",
                    *span,
                    "using requires a CC number from 0 to 127 and a parameter or scene bank target",
                ));
                continue;
            }
            if let RouteTarget::SceneBank { scenes } = target
                && let Err(error) = validate_scene_bank(program, scenes, *span)
            {
                diagnostics.push(error);
                continue;
            }
            if seen.insert(name) {
                match self.compile_midi_map(name, *span) {
                    Ok(Some(table)) => definitions.push(table),
                    Ok(None) => {}
                    Err(error) => diagnostics.push(error),
                }
            }
            if let RouteTarget::SceneBank { scenes } = target
                && let Some((_, table)) = definitions.iter().find(|(key, _)| {
                    key.strip_prefix(MIDI_MAP_PREFIX)
                        .or_else(|| key.strip_prefix(MIDI_TRANSITIONS_PREFIX))
                        == Some(name.as_str())
                })
                && let Some(value) = largest_midi_selection(table)
                && value >= scenes.len()
            {
                diagnostics.push(CompileDiagnostic::new(
                    "dsl.midi-scene-bank",
                    *span,
                    format!(
                        "mapping `{name}` can select slot {value} from a bank of {} scenes",
                        scenes.len()
                    ),
                ));
            }
        }
    }

    fn compile_midi_map(
        &mut self,
        name: &str,
        span: Span,
    ) -> Result<Option<(String, CoreExpr)>, CompileDiagnostic> {
        let core = self
            .bindings
            .get(name)
            .and_then(|binding| binding.core.as_ref());
        let Some(core) = core else {
            return Err(midi_type(name, span));
        };
        let DslType::Function {
            parameters,
            result,
            row,
        } = &core.ty
        else {
            return Err(midi_type(name, span));
        };
        let stateful = match (parameters.as_slice(), result.as_ref()) {
            ([DslType::Integer], DslType::Integer) => false,
            ([DslType::Integer, DslType::Integer], DslType::Tuple(items))
                if items == &[DslType::Integer, DslType::Integer] =>
            {
                true
            }
            _ => return Err(midi_type(name, span)),
        };
        require_handled(core, "MIDI mapping")?;
        require_empty(row, span, "MIDI mapping")?;
        if core
            .effects
            .iter()
            .any(|effect| *effect != EffectClass::Pure)
        {
            return Err(CompileDiagnostic::new(
                "dsl.midi-mapping-effect",
                span,
                format!("MIDI mapping `{name}` needs a pure function"),
            ));
        }
        if !self.holes.is_empty() {
            return Ok(None);
        }
        let table_type = DslType::List(Box::new(DslType::Integer));
        let (prefix, node) = if stateful {
            let table =
                reduce::midi_cc_transitions(core, name, span, &self.definitions, self.providers)?;
            (
                MIDI_TRANSITIONS_PREFIX,
                self.node(
                    span,
                    table_type,
                    BTreeSet::new(),
                    CoreForm::MidiCcTransitions(table),
                    None,
                ),
            )
        } else {
            let table = reduce::midi_cc_map(core, name, span, &self.definitions, self.providers)?;
            (
                MIDI_MAP_PREFIX,
                self.literal(
                    span,
                    table_type,
                    PackageValue::List(
                        table
                            .into_iter()
                            .map(|byte| PackageValue::Integer(i64::from(byte)))
                            .collect(),
                    ),
                ),
            )
        };
        Ok(Some((format!("{prefix}{name}"), node)))
    }
}

pub(super) fn validate_scene_bank(
    program: &Program,
    scenes: &[String],
    span: Span,
) -> Result<(), CompileDiagnostic> {
    if scenes.is_empty()
        || scenes.len() > 128
        || scenes.iter().collect::<BTreeSet<_>>().len() != scenes.len()
    {
        return Err(CompileDiagnostic::new(
            "dsl.midi-scene-bank",
            span,
            "a scene bank needs 1 to 128 distinct names",
        ));
    }
    if let Some(unknown) = scenes.iter().find(|scene| {
        !program.statements.iter().any(|statement| match statement {
            Stmt::LoopDecl { name, .. } | Stmt::SectionDecl { name, .. } => name == *scene,
            _ => false,
        })
    }) {
        return Err(CompileDiagnostic::new(
            "dsl.midi-scene-bank",
            span,
            format!("no section or loop named `{unknown}` in the score"),
        ));
    }
    Ok(())
}

fn largest_midi_selection(table: &CoreExpr) -> Option<usize> {
    match &table.form {
        CoreForm::MidiCcTransitions(pairs) => pairs
            .iter()
            .step_by(2)
            .max()
            .map(|&value| usize::from(value)),
        CoreForm::Literal(PackageValue::List(values)) => values
            .iter()
            .filter_map(|value| {
                let PackageValue::Integer(value) = value else {
                    return None;
                };
                usize::try_from(*value).ok()
            })
            .max(),
        _ => None,
    }
}

pub(crate) fn midi_cc_maps(
    expanded: &ExpandedProgram,
) -> Result<BTreeMap<String, [u8; 128]>, CompileDiagnostic> {
    expanded
        .definitions
        .iter()
        .filter_map(|(name, core)| {
            let name = name.strip_prefix(MIDI_MAP_PREFIX)?;
            let table = match &core.value {
                Some(PackageValue::List(items)) if items.len() == 128 => {
                    let mut table = [0; 128];
                    for (slot, item) in table.iter_mut().zip(items) {
                        let PackageValue::Integer(value @ 0..=127) = item else {
                            return Some(Err(invalid_table(name, core.span)));
                        };
                        *slot = *value as u8;
                    }
                    Ok((name.to_owned(), table))
                }
                _ => Err(invalid_table(name, core.span)),
            };
            Some(table)
        })
        .collect()
}

fn invalid_table(name: &str, span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.midi-mapping-table",
        span,
        format!("invalid prepared table for MIDI mapping `{name}`"),
    )
}

pub(crate) fn midi_cc_transitions(
    expanded: &ExpandedProgram,
) -> Result<BTreeMap<String, Arc<[u8]>>, CompileDiagnostic> {
    expanded
        .definitions
        .iter()
        .filter_map(|(name, core)| {
            let name = name.strip_prefix(MIDI_TRANSITIONS_PREFIX)?;
            let CoreForm::MidiCcTransitions(table) = &core.form else {
                return Some(Err(invalid_table(name, core.span)));
            };
            if !valid_cc_transitions(table) {
                return Some(Err(invalid_table(name, core.span)));
            }
            Some(Ok((name.to_owned(), Arc::from(table.as_slice()))))
        })
        .collect()
}

pub(crate) fn valid_cc_transitions(table: &[u8]) -> bool {
    table.len() == MIDI_CC_TRANSITION_BYTES && table.is_ascii()
}

fn midi_type(name: &str, span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.midi-mapping-type",
        span,
        format!(
            "MIDI mapping `{name}` needs `(Integer) -> Integer` or `(Integer, Integer) -> (Integer, Integer)`"
        ),
    )
}

fn clause_effects(clauses: &BTreeMap<String, CoreExpr>) -> BTreeSet<EffectClass> {
    let mut effects = merged_effects(clauses.values());
    for clause in clauses.values() {
        if let DslType::Function { row, .. } = &clause.ty {
            effects.extend(row.clone().into_effects());
        }
    }
    effects
}

pub(super) fn handler_layers(ty: &DslType) -> Option<&[DslType]> {
    match ty {
        DslType::Handler { .. } => Some(std::slice::from_ref(ty)),
        DslType::HandlerStack(layers) => Some(layers),
        _ => None,
    }
}

fn handler_answer(layer: &DslType) -> Option<&DslType> {
    match layer {
        DslType::Handler { answer, .. } => answer.as_deref(),
        _ => None,
    }
}

fn check_handler_answer(
    answer: &DslType,
    actual: &DslType,
    span: Span,
) -> Result<(), CompileDiagnostic> {
    if accepts(answer, actual) {
        return Ok(());
    }
    Err(CompileDiagnostic::new(
        "dsl.handler-answer-type",
        span,
        format!("handler answers `{answer}` but the computation returns `{actual}`"),
    ))
}

pub(super) fn residual(
    effects: BTreeSet<EffectClass>,
    instance: &str,
    total: bool,
) -> BTreeSet<EffectClass> {
    effects
        .into_iter()
        .filter_map(|effect| match effect {
            EffectClass::Operation(name) if name == instance && total => None,
            EffectClass::MaskedOperation {
                instance: name,
                layers,
            } if name == instance => Some(if layers <= 1 {
                EffectClass::Operation(name)
            } else {
                EffectClass::MaskedOperation {
                    instance: name,
                    layers: layers - 1,
                }
            }),
            other => Some(other),
        })
        .collect()
}

fn mask_shape(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new("dsl.mask-shape", span, "write mask(instance, computation)")
}

pub(super) fn mask_depth(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.mask-depth",
        span,
        "too many nested masks for one effect instance",
    )
}

fn resumption_count(expr: &Expr) -> usize {
    match expr {
        Expr::Call { func, args, .. } if func == "handler" => {
            args.iter().map(resumption_count).sum()
        }
        Expr::Call {
            func, args, kwargs, ..
        } if func == "resume" => {
            1 + args.iter().map(resumption_count).sum::<usize>()
                + kwargs
                    .iter()
                    .map(|arg| resumption_count(&arg.value))
                    .sum::<usize>()
        }
        Expr::If {
            cond,
            then,
            otherwise,
        } => resumption_count(cond) + resumption_count(then).max(resumption_count(otherwise)),
        Expr::Match { scrutinee, cases } => {
            resumption_count(scrutinee)
                + cases
                    .iter()
                    .filter_map(|case| case.guard.as_ref())
                    .map(resumption_count)
                    .sum::<usize>()
                + cases
                    .iter()
                    .map(|case| resumption_count(&case.body))
                    .max()
                    .unwrap_or_default()
        }
        _ => crate::transform_checks::expr_children(expr)
            .into_iter()
            .map(resumption_count)
            .sum(),
    }
}

fn resumption_limit(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.resumption-limit",
        span,
        format!("resumes must be an integer literal from 0 to {MAX_RESUMPTIONS}"),
    )
}

fn state_type(ty: &DslType) -> bool {
    match ty {
        DslType::Unit
        | DslType::Bool
        | DslType::Integer
        | DslType::Text
        | DslType::Symbol
        | DslType::Axis(_)
        | DslType::Index(_)
        | DslType::IndexMap { .. } => true,
        DslType::List(item) | DslType::Family { item, .. } => state_type(item),
        DslType::Tuple(items) => items.iter().all(state_type),
        DslType::Record(fields)
        | DslType::FamilyBy { slots: fields, .. }
        | DslType::Variant {
            alternatives: fields,
            tail: None,
        } => fields.values().all(state_type),
        _ => false,
    }
}

fn unknown_instance(instance: &str, span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.unknown-effect-instance",
        span,
        format!("no operations declared for effect instance `{instance}`"),
    )
}

fn foreign_handler_shape(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.foreign-handler-shape",
        span,
        "write foreign_handler(instance, 'provider', 'handler')",
    )
}

pub(super) fn missing_provider(
    provider: &neume_package::StableKey,
    handler: &neume_package::StableKey,
    span: Span,
) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.foreign-provider-missing",
        span,
        format!("provider `{provider}` handler `{handler}` is not attached"),
    )
    .with_remediation(
        "attach that handler in the application or supply an authored handler in the score",
    )
}

fn unknown_interface(interface: &str, span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.unknown-effect-interface",
        span,
        format!("declare operations for effect interface `{interface}` before using it here"),
    )
}

pub(super) fn instance_parameter(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.effect-instance-parameter",
        span,
        "write `name: Instance[interface]` on a function parameter",
    )
}

fn forward_syntax(span: Span) -> CompileDiagnostic {
    CompileDiagnostic::new(
        "dsl.handler-forward-syntax",
        span,
        "list forwarded operation names as symbols, e.g. forward=[:read]",
    )
}

fn type_mentions(ty: &DslType, instance: &str) -> bool {
    let mentions = |ty: &DslType| type_mentions(ty, instance);
    let row_mentions = |row: &EffectRow| {
        row.names_instance(instance) || row.tails.values().any(|lacks| lacks.contains(instance))
    };
    match ty {
        DslType::Function {
            parameters,
            result,
            row,
        } => parameters.iter().any(mentions) || mentions(result) || row_mentions(row),
        DslType::Handler {
            instance: handled,
            answer,
            row,
            ..
        } => handled == instance || answer.as_deref().is_some_and(mentions) || row_mentions(row),
        DslType::List(item)
        | DslType::Family { item, .. }
        | DslType::Constraint(item)
        | DslType::Policy(item) => mentions(item),
        DslType::EffectInstance { identity, .. } => identity == instance,
        DslType::Tuple(items) | DslType::HandlerStack(items) => items.iter().any(mentions),
        DslType::Record(fields)
        | DslType::OpenRecord { fields, .. }
        | DslType::Variant {
            alternatives: fields,
            ..
        }
        | DslType::FamilyBy { slots: fields, .. } => fields.values().any(mentions),
        DslType::Transform { source, target }
        | DslType::Realizer { source, target }
        | DslType::RealizationRequest { source, target } => mentions(source) || mentions(target),
        _ => false,
    }
}
