//! Static interfaces and specialization of typed score modules.

use std::collections::{BTreeMap, BTreeSet};

use super::{Binding, CompileDiagnostic, Compiler, CoreExpr, DslType, EffectClass, rows};
use crate::ast::{Span, Stmt, TypedMember};

type Signature = BTreeMap<String, DslType>;
type Bindings = BTreeMap<String, Binding>;
type Definitions = Vec<(String, CoreExpr)>;

#[derive(Default)]
pub(super) struct ModuleTable {
    signatures: BTreeMap<String, Signature>,
    structures: BTreeMap<String, Bindings>,
    functors: BTreeMap<String, Functor>,
}

#[derive(Clone)]
struct Functor {
    parameters: Vec<(String, Signature)>,
    result: Signature,
    body: Vec<Stmt>,
    captured: Bindings,
}

pub(super) struct Scope {
    name: String,
    exports: BTreeSet<String>,
    aliases: BTreeSet<String>,
}

impl Scope {
    pub(super) fn qualify(&self, member: &str) -> String {
        let private = if self.exports.contains(member) {
            ""
        } else {
            "$"
        };
        format!("{private}{}.{member}", self.name)
    }
}

impl Compiler<'_> {
    pub(super) fn declare_module_signature(
        &mut self,
        name: &str,
        members: &[TypedMember],
        span: Span,
    ) -> Result<(), CompileDiagnostic> {
        let mut signature = BTreeMap::new();
        for member in members {
            let ty = self.resolve_type(&member.annotation)?;
            if !rows::closed(&ty) {
                return Err(error(
                    "dsl.module-member-type",
                    member.annotation.span,
                    format!(
                        "signature member `{}` must have a closed type, found `{ty}`",
                        member.name
                    ),
                ));
            }
            if signature.insert(member.name.clone(), ty).is_some() {
                return Err(error(
                    "dsl.duplicate-signature-member",
                    member.annotation.span,
                    format!("signature `{name}` repeats member `{}`", member.name),
                ));
            }
        }
        if self.typed_modules.signatures.contains_key(name) {
            return Err(error(
                "dsl.duplicate-module-signature",
                span,
                format!("signature `{name}` is already declared"),
            ));
        }
        self.typed_modules
            .signatures
            .insert(name.to_owned(), signature);
        Ok(())
    }

    pub(super) fn elaborate_module(
        &mut self,
        stmt: &Stmt,
    ) -> Option<Result<Definitions, CompileDiagnostic>> {
        match stmt {
            Stmt::ModuleDecl {
                signature: Some(_), ..
            } => Some(self.define_module(stmt)),
            Stmt::ModuleApplyDecl {
                span,
                name,
                functor,
                arguments,
            } => Some(self.apply_module(*span, name, functor, arguments)),
            _ => None,
        }
    }

    pub(super) fn module_namespace(&self, name: &str) -> bool {
        self.typed_modules.structures.contains_key(name)
            || self.typed_modules.functors.contains_key(name)
            || self
                .scope
                .as_ref()
                .is_some_and(|scope| scope.aliases.contains(name))
    }

    fn signature(&self, name: &str, span: Span) -> Result<Signature, CompileDiagnostic> {
        self.typed_modules
            .signatures
            .get(name)
            .cloned()
            .ok_or_else(|| {
                error(
                    "dsl.unknown-module-signature",
                    span,
                    format!("unknown signature `{name}`"),
                )
            })
    }

    fn ensure_fresh_module(&self, name: &str, span: Span) -> Result<(), CompileDiagnostic> {
        if self.module_namespace(name) {
            return Err(error(
                "dsl.duplicate-module",
                span,
                format!("module name `{name}` is already in use"),
            ));
        }
        Ok(())
    }

    fn define_module(&mut self, stmt: &Stmt) -> Result<Definitions, CompileDiagnostic> {
        let Stmt::ModuleDecl {
            span,
            name,
            params: parameters,
            signature: Some(signature),
            extends,
            exports,
            body,
        } = stmt
        else {
            unreachable!("called for a typed module")
        };
        let span = *span;
        self.ensure_fresh_module(name, span)?;
        let result = self.signature(signature, span)?;
        if !extends.is_empty() || !exports.is_empty() {
            return Err(error(
                "dsl.typed-module-header",
                span,
                "the signature determines a typed module's exports. Put reusable definitions in its body or pass a module parameter",
            ));
        }
        let captured = self.bindings.clone();
        if parameters.is_empty() {
            let (definitions, public) =
                self.module_body(name, &result, body, captured, &[], span)?;
            self.install_module(name, public);
            return Ok(definitions);
        }
        let mut aliases = BTreeSet::new();
        let parameters = parameters
            .iter()
            .map(|parameter| {
                if parameter.sort.is_empty()
                    || parameter.default.is_some()
                    || !aliases.insert(&parameter.name)
                {
                    return Err(error(
                        "dsl.functor-parameter",
                        span,
                        format!(
                            "functor parameter `{}` needs a unique name and a signature",
                            parameter.name
                        ),
                    ));
                }
                Ok((
                    parameter.name.clone(),
                    self.signature(&parameter.sort, span)?,
                ))
            })
            .collect::<Result<Vec<_>, _>>()?;

        // Check the template against formal interfaces before any application.
        let abstract_arguments: Vec<_> = parameters
            .iter()
            .map(|(alias, signature)| {
                let members = signature
                    .iter()
                    .map(|(member, ty)| {
                        (
                            member.clone(),
                            Binding {
                                ty: ty.clone(),
                                core: None,
                                origin: format!("{alias}.{member}"),
                            },
                        )
                    })
                    .collect();
                (alias.clone(), members)
            })
            .collect();
        let identities = self.identities.len();
        let lints = self.lints.len();
        let internal = format!("$functor.{name}");
        let checked = self.module_body(
            &internal,
            &result,
            body,
            captured.clone(),
            &abstract_arguments,
            span,
        );
        self.identities.truncate(identities);
        self.lints.truncate(lints);
        let public_prefix = format!("{internal}.");
        let private_prefix = format!("${internal}.");
        self.definitions
            .retain(|key, _| !key.starts_with(&public_prefix) && !key.starts_with(&private_prefix));
        checked?;
        self.typed_modules.functors.insert(
            name.to_owned(),
            Functor {
                parameters,
                result,
                body: body.clone(),
                captured,
            },
        );
        Ok(Vec::new())
    }

    fn apply_module(
        &mut self,
        span: Span,
        name: &str,
        functor: &str,
        arguments: &[String],
    ) -> Result<Definitions, CompileDiagnostic> {
        self.ensure_fresh_module(name, span)?;
        let template = self
            .typed_modules
            .functors
            .get(functor)
            .cloned()
            .ok_or_else(|| {
                error(
                    "dsl.unknown-functor",
                    span,
                    format!("unknown functor `{functor}`"),
                )
            })?;
        if arguments.len() != template.parameters.len() {
            return Err(error(
                "dsl.functor-arity",
                span,
                format!(
                    "`{functor}` needs {} module argument(s), found {}",
                    template.parameters.len(),
                    arguments.len()
                ),
            ));
        }
        let arguments = template
            .parameters
            .iter()
            .zip(arguments)
            .map(|((alias, signature), argument)| {
                let module = self.typed_modules.structures.get(argument).ok_or_else(|| {
                    error(
                        "dsl.unknown-module",
                        span,
                        format!("argument `{alias}` needs a module, found `{argument}`"),
                    )
                })?;
                let checked = match_signature(
                    signature,
                    module,
                    &format!("module `{argument}` for parameter `{alias}`"),
                    span,
                )?;
                Ok((alias.clone(), checked))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (definitions, public) = self.module_body(
            name,
            &template.result,
            &template.body,
            template.captured,
            &arguments,
            span,
        )?;
        self.install_module(name, public);
        Ok(definitions)
    }

    fn install_module(&mut self, name: &str, members: Bindings) {
        for (label, binding) in &members {
            self.bindings
                .insert(format!("{name}.{label}"), binding.clone());
        }
        self.typed_modules
            .structures
            .insert(name.to_owned(), members);
    }

    fn module_body(
        &mut self,
        name: &str,
        result: &Signature,
        body: &[Stmt],
        mut scope: Bindings,
        arguments: &[(String, Bindings)],
        span: Span,
    ) -> Result<(Definitions, Bindings), CompileDiagnostic> {
        let mut expected = result.clone();
        for stmt in body {
            match stmt {
                Stmt::ValueDecl { name, .. } => {
                    scope.remove(name);
                }
                Stmt::TypeSignatureDecl {
                    name,
                    annotation,
                    span,
                    effects,
                    ..
                } => {
                    if effects.is_some() {
                        return Err(error(
                            "dsl.module-effect",
                            *span,
                            "declare effect rows on top-level definitions",
                        ));
                    }
                    let ty = self.resolve_type(annotation)?;
                    if expected
                        .insert(name.clone(), ty.clone())
                        .is_some_and(|previous| previous != ty)
                    {
                        return Err(error(
                            "dsl.module-signature-mismatch",
                            *span,
                            format!("declarations require different types for `{name}`"),
                        ));
                    }
                }
                _ => {
                    return Err(error(
                        "dsl.typed-module-body",
                        stmt.span(),
                        "use typed value definitions and type annotations inside a typed module",
                    ));
                }
            }
        }
        for (alias, members) in arguments {
            let prefix = format!("{alias}.");
            scope.retain(|name, _| !name.starts_with(&prefix));
            scope.extend(
                members
                    .iter()
                    .map(|(label, binding)| (format!("{alias}.{label}"), binding.clone())),
            );
        }
        let old_bindings = std::mem::replace(&mut self.bindings, scope);
        let old_signatures = std::mem::replace(&mut self.signatures, expected);
        let old_scope = self.scope.replace(Scope {
            name: name.to_owned(),
            exports: result.keys().cloned().collect(),
            aliases: arguments.iter().map(|(alias, _)| alias.clone()).collect(),
        });
        let compiled = (|| {
            let mut definitions = Vec::new();
            let mut local = BTreeMap::new();
            for stmt in body {
                if let Stmt::ValueDecl {
                    name,
                    params,
                    value,
                    span,
                } = stmt
                {
                    let (origin, core) = self.compile_definition(name, params, value, *span)?;
                    if core
                        .effects
                        .iter()
                        .any(|effect| *effect != EffectClass::Pure)
                        || matches!(&core.ty, DslType::Function { row, .. } if !row.is_empty())
                    {
                        return Err(error(
                            "dsl.module-effect",
                            *span,
                            format!("typed module member `{name}` needs a pure definition"),
                        ));
                    }
                    local.insert(name.clone(), self.bindings[name].clone());
                    definitions.push((origin, core));
                }
            }
            let public = match_signature(result, &local, &format!("module `{name}`"), span)?;
            Ok((definitions, public))
        })();
        self.bindings = old_bindings;
        self.signatures = old_signatures;
        self.scope = old_scope;
        compiled
    }
}

fn match_signature(
    signature: &Signature,
    implementation: &Bindings,
    description: &str,
    span: Span,
) -> Result<Bindings, CompileDiagnostic> {
    signature
        .iter()
        .map(|(member, expected)| {
            let Some(binding) = implementation.get(member) else {
                return Err(error(
                    "dsl.module-signature-mismatch",
                    span,
                    format!("{description} is missing `{member}: {expected}`"),
                ));
            };
            if &binding.ty != expected {
                return Err(error(
                    "dsl.module-signature-mismatch",
                    span,
                    format!(
                        "{description} has `{member}: {}`, expected `{expected}`",
                        binding.ty
                    ),
                ));
            }
            Ok((member.clone(), binding.clone()))
        })
        .collect()
}

fn error(code: &str, span: Span, message: impl Into<String>) -> CompileDiagnostic {
    CompileDiagnostic::new(code, span, message)
}
