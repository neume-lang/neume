//! Translate a parsed `Program` into a panproto `Schema`.
//!
//! Every neume DSL declaration has a denotational meaning as a node
//! (or sub-graph) in a panproto schema. The denotational-design
//! chapter pins these correspondences explicitly: records / ADTs are
//! `record` vertices, modules are `module` vertices that aggregate
//! their body via `body` edges, bus / voice / section / device /
//! surface / mapping / transform / improv / macro / cue / constraint each
//! become a vertex of the matching kind, and sort references
//! materialise vertex IDs in the schema's reference space.
//!
//! The translation is *total but partial-information*: every supported
//! statement is denoted. Generic top-level values and domain declarations
//! retain recursively addressable syntax/structure. Runtime expressions use
//! explicit `code` vertices at the materialized execution boundary.

use std::collections::BTreeSet;

use panproto_schema::{EdgeRule, Protocol, Schema, SchemaBuilder, SchemaError};

use crate::ast::{AttrEntry, AttrValue, BusBody, Expr, Program, SortExpr, Stmt};
use crate::unparse::{unparse_expr, unparse_sort_expr};
use neume_bus::PortKind;
use neume_core::{IdentityDomain, SemanticId};

/// Protocol identifier used for all neume schemas.
pub const NEUME_PROTOCOL: &str = "neume";

/// Vertex kinds emitted by [`denote`]. Listed here so the wire-level
/// protocol object stays consistent with the translator.
pub const VERTEX_KINDS: &[&str] = &[
    "record",
    "field",
    "module",
    "bus",
    "group",
    "voice",
    "section",
    "loop",
    "theory",
    "expression",
    "expression-object",
    "expression-array",
    "expression-field",
    "expression-string",
    "expression-number",
    "expression-boolean",
    "expression-null",
    "device",
    "surface",
    "mapping",
    "param-mapping",
    "transform",
    "improv-kernel",
    "macro",
    "mod",
    "send",
    "send-route",
    "scene",
    "cue",
    "on-cue",
    "constraint",
    "hook",
    "album",
    "zoom",
    "import",
    "package-use",
    "export",
    "let",
    "value",
    "type-signature",
    "effect-operation",
    "directive",
    "tempo",
    "midi-clock",
    "midi-input",
    "midi-port",
    "midi-route",
    "midi-target",
    "sort",
    "code",
    "primitive",
];

/// Edge kinds emitted by [`denote`].
pub const EDGE_KINDS: &[&str] = &[
    "prop",
    "body",
    "extends",
    "exports",
    "param",
    "target",
    "profile",
    "voice",
    "rule",
    "complement",
    "handler",
    "state",
    "scene",
    "intensity",
    "theory-override",
    "of-sort",
    "code",
    "selector",
    "alias",
    "host",
    "port",
    "source",
    "expression-value",
    "argument",
    "item",
    "field",
    "value",
];

const EXPRESSION_NODE_DOMAIN: IdentityDomain =
    IdentityDomain::new("neume.dsl.expression-schema-node");

/// Failure modes for [`denote`].
#[derive(Debug, thiserror::Error)]
pub enum DenoteError {
    /// `panproto_schema::SchemaBuilder` rejected a vertex or edge.
    #[error(transparent)]
    Schema(#[from] SchemaError),
    /// Internal consistency violation in the Term/Handler pipeline.
    #[error("denote: internal pipeline error: {detail}")]
    Internal {
        /// Human-readable description of the broken invariant.
        detail: String,
    },
}

/// Build the neume `Protocol` used by every denotation. Pure data;
/// callers can hold one and re-use it across many `denote` calls.
#[must_use]
pub fn neume_protocol() -> Protocol {
    Protocol {
        name: NEUME_PROTOCOL.to_owned(),
        schema_theory: "ThNeume".to_owned(),
        instance_theory: "ThNeumeModel".to_owned(),
        schema_composition: None,
        instance_composition: None,
        edge_rules: EDGE_KINDS
            .iter()
            .map(|k| EdgeRule {
                edge_kind: (*k).to_owned(),
                src_kinds: Vec::new(),
                tgt_kinds: Vec::new(),
            })
            .collect(),
        obj_kinds: VERTEX_KINDS.iter().map(|k| (*k).to_owned()).collect(),
        constraint_sorts: Vec::new(),
        has_order: true,
        has_coproducts: true,
        has_recursion: true,
        has_causal: false,
        nominal_identity: true,
        has_defaults: true,
        has_coercions: false,
        has_mergers: false,
        has_policies: false,
        ..Protocol::default()
    }
}

/// Translate `prog` into a panproto [`Schema`] under [`neume_protocol`].
///
/// The graph encodes every reachable declaration as a vertex of the
/// matching kind, with body / prop / extends / target / param edges
/// per the denotational chapter. Expression-level bodies are emitted
/// as `code` vertices tagged with the unparsed source text; this is
/// a faithful, not lossy, representation: round-tripping the schema
/// through panproto-gat preserves the exact source.
/// Materialise a `Program` into a panproto `Schema` via the unified
/// Term/Handler pipeline.
///
/// Internally constructs a single `Term` perform of
/// `EffectFamily::Schema / denote_program` and drives it through
/// [`crate::handlers::DslSchemaHandler`]. The Handler is the
/// canonical execution path; this function is its only entry
/// point from outside `neume-dsl`.
pub fn denote(prog: &Program) -> Result<Schema, DenoteError> {
    use neume_effect::{Effect, EffectFamily, Term, run};
    use panproto_gat::ModelValue;

    let mut handler = crate::handlers::DslSchemaHandler::new(prog);
    let term: Term<()> = Term::perform(
        Effect::new(EffectFamily::Schema, "denote_program", ModelValue::Null),
        |_| (),
    );
    match run(term, &mut handler) {
        Ok(()) => handler
            .last_schema
            .take()
            .ok_or_else(|| DenoteError::Internal {
                detail: "DslSchemaHandler returned Ok but produced no schema".to_owned(),
            }),
        Err(_) => handler.last_error.take().map_or_else(
            || {
                Err(DenoteError::Internal {
                    detail: "DslSchemaHandler returned Err with no captured DenoteError".to_owned(),
                })
            },
            Err,
        ),
    }
}

/// Direct interpreter for `denote`. Called by
/// [`crate::handlers::DslSchemaHandler`]; never invoked directly
/// from outside `neume-dsl` (use [`denote`] instead).
pub(crate) fn denote_impl(prog: &Program) -> Result<Schema, DenoteError> {
    let expanded = crate::desugar::desugar_program(prog);
    let prog = &expanded;
    let protocol = neume_protocol();
    let mut builder = SchemaBuilder::new(&protocol);
    let mut counter: u64 = 0;
    let mut sort_ids: BTreeSet<String> = BTreeSet::new();

    for stmt in &prog.statements {
        let (nb, _) = denote_stmt(builder, stmt, None, &mut counter, &mut sort_ids)?;
        builder = nb;
    }

    Ok(builder.build()?)
}

/// Returns `(builder, Some(top_vertex_id))` after denoting `stmt`.
/// `top_vertex_id` is the canonical vertex this statement created
/// (the record / module / bus / voice / ... vertex). When `parent`
/// is `Some(parent_id)`, this function attaches a `body` edge from
/// `parent_id` to `top_vertex_id` so module / zoom / hook
/// containment is recorded.
fn denote_stmt(
    mut b: SchemaBuilder,
    stmt: &Stmt,
    parent: Option<&str>,
    counter: &mut u64,
    sort_ids: &mut BTreeSet<String>,
) -> Result<(SchemaBuilder, Option<String>), DenoteError> {
    let top: Option<String> = match stmt {
        Stmt::InstrumentDecl { .. }
        | Stmt::InlineVoiceDecl { .. }
        | Stmt::RoleVoicesDecl { .. } => {
            unreachable!("ergonomic declarations are lowered before denotation")
        }
        Stmt::RecordDecl { name, fields, .. } => {
            let rid = vertex_id("record", name, counter);
            b = b.vertex(&rid, "record", None)?;
            for f in fields {
                let fid = format!("{rid}.{}", f.name);
                b = b.vertex(&fid, "field", None)?;
                b = b.edge(&rid, &fid, "prop", Some(f.name.as_str()))?;
                b = denote_field_sort(b, &fid, &f.sort, sort_ids, counter)?;
            }
            Some(rid)
        }
        Stmt::ModuleDecl {
            name,
            params,
            signature,
            extends,
            exports,
            body,
            ..
        } => {
            let mid = vertex_id("module", name, counter);
            b = b.vertex(&mid, "module", None)?;
            if let Some(signature) = signature {
                b = b.constraint(&mid, "signature", signature);
            }
            for p in params {
                let pid = format!("{mid}.param.{}", p.name);
                b = b.vertex(&pid, "field", None)?;
                b = b.edge(&mid, &pid, "param", Some(p.name.as_str()))?;
                if !p.sort.is_empty() {
                    let (nb, sid) = ensure_sort(
                        b,
                        &SortExpr::Identifier {
                            name: p.sort.clone(),
                        },
                        sort_ids,
                        counter,
                    )?;
                    b = nb;
                    b = b.edge(&pid, &sid, "of-sort", None)?;
                }
            }
            for super_module in extends {
                let target = sort_vertex_id(super_module);
                b = ensure_named_sort(b, &target, sort_ids)?;
                b = b.edge(&mid, &target, "extends", None)?;
            }
            for ex in exports {
                let exid = format!("{mid}.export.{ex}");
                b = b.vertex(&exid, "export", None)?;
                b = b.edge(&mid, &exid, "exports", Some(ex.as_str()))?;
            }
            for inner in body {
                let (nb, _) = denote_stmt(b, inner, Some(&mid), counter, sort_ids)?;
                b = nb;
            }
            Some(mid)
        }
        Stmt::BusDecl {
            name, body, attrs, ..
        } => {
            let bid = vertex_id("bus", name, counter);
            b = b.vertex(&bid, "bus", None)?;
            match body {
                BusBody::Target(t) => {
                    let tag: std::borrow::Cow<'_, str> = match &t.kind {
                        PortKind::Device => "device".into(),
                        PortKind::Osc => "osc".into(),
                        PortKind::Cv => "cv".into(),
                        PortKind::Midi => "midi".into(),
                        PortKind::Synth => "synth".into(),
                        PortKind::Vst3 => "vst3".into(),
                        PortKind::Clap => "clap".into(),
                        PortKind::Audio => "audio".into(),
                        PortKind::Custom(s) => format!("custom-{s}").into(),
                    };
                    let tid = format!("{bid}.target.{tag}");
                    b = b.vertex(&tid, "primitive", None)?;
                    b = b.edge(&bid, &tid, "target", Some(t.value.as_str()))?;
                }
                BusBody::Kit { strokes } => {
                    let values = strokes
                        .iter()
                        .map(|stroke| Expr::TupleExpr {
                            items: vec![
                                Expr::Symbol {
                                    name: stroke.name.clone(),
                                },
                                Expr::Symbol {
                                    name: stroke.preset.clone(),
                                },
                            ],
                        })
                        .collect();
                    let expr = Expr::ListExpr { items: values };
                    let (nb, cid) = code_vertex(b, bid.as_str(), "kit", &expr, counter)?;
                    b = nb;
                    b = b.edge(&bid, &cid, "code", Some("kit"))?;
                }
                BusBody::Projection(expr) => {
                    let (nb, cid) = code_vertex(b, bid.as_str(), "projection", expr, counter)?;
                    b = nb;
                    b = b.edge(&bid, &cid, "code", Some("projection"))?;
                }
            }
            b = attach_attrs(b, &bid, attrs)?;
            Some(bid)
        }
        Stmt::VoiceDecl {
            name, bus, body, ..
        } => {
            let vid = vertex_id("voice", name, counter);
            b = b.vertex(&vid, "voice", None)?;
            let bus_id = vertex_id_for_named("bus", bus);
            if !b.has_vertex(&bus_id) {
                b = b.vertex(&bus_id, "bus", None)?;
            }
            b = b.edge(&vid, &bus_id, "target", Some(bus.as_str()))?;
            let (nb, cid) = code_vertex(b, vid.as_str(), "body", body, counter)?;
            b = nb;
            b = b.edge(&vid, &cid, "code", Some("body"))?;
            Some(vid)
        }
        Stmt::LoopDecl { name, voices, .. } => {
            let lid = vertex_id("loop", name, counter);
            b = b.vertex(&lid, "loop", None)?;
            if let crate::ast::SectionVoices::Named { names } = voices {
                for v in names {
                    let vid = vertex_id_for_named("voice", v);
                    if !b.has_vertex(&vid) {
                        b = b.vertex(&vid, "voice", None)?;
                    }
                    b = b.edge(&lid, &vid, "voice", Some(v.as_str()))?;
                }
            }
            Some(lid)
        }
        Stmt::SectionDecl {
            name,
            voices,
            intensity,
            scene,
            theory_override,
            ..
        } => {
            let sid = vertex_id("section", name, counter);
            b = b.vertex(&sid, "section", None)?;
            if let crate::ast::SectionVoices::Named { names } = voices {
                for v in names {
                    let vid = vertex_id_for_named("voice", v);
                    if !b.has_vertex(&vid) {
                        b = b.vertex(&vid, "voice", None)?;
                    }
                    b = b.edge(&sid, &vid, "voice", Some(v.as_str()))?;
                }
            }
            if !scene.is_empty() {
                let scene_id = vertex_id_for_named("scene", scene);
                if !b.has_vertex(&scene_id) {
                    b = b.vertex(&scene_id, "scene", None)?;
                }
                b = b.edge(&sid, &scene_id, "scene", Some(scene.as_str()))?;
            }
            if let Some(int_expr) = intensity {
                let (nb, cid) = code_vertex(b, sid.as_str(), "intensity", int_expr, counter)?;
                b = nb;
                b = b.edge(&sid, &cid, "intensity", None)?;
            }
            if let Some(to) = theory_override {
                let (nb, cid) = code_vertex(
                    b,
                    sid.as_str(),
                    &format!("theory.{}", to.axis),
                    &to.value,
                    counter,
                )?;
                b = nb;
                b = b.edge(&sid, &cid, "theory-override", Some(to.axis.as_str()))?;
            }
            Some(sid)
        }
        Stmt::TheoryDecl { axis, value, .. } => {
            let tid = vertex_id("theory", axis, counter);
            b = b.vertex(&tid, "theory", None)?;
            let (nb, cid) = code_vertex(b, tid.as_str(), "value", value, counter)?;
            b = nb;
            b = b.edge(&tid, &cid, "code", Some("value"))?;
            Some(tid)
        }
        Stmt::DeviceDecl {
            name,
            profile,
            attrs,
            ..
        } => {
            let did = vertex_id("device", name, counter);
            b = b.vertex(&did, "device", None)?;
            let pid = sort_vertex_id(&profile.join("."));
            b = ensure_named_sort(b, &pid, sort_ids)?;
            b = b.edge(
                &did,
                &pid,
                "profile",
                Some(profile.last().map_or("", String::as_str)),
            )?;
            b = attach_attrs(b, &did, attrs)?;
            Some(did)
        }
        Stmt::SurfaceDecl { name, body, .. } => {
            let sid = vertex_id("surface", name, counter);
            b = b.vertex(&sid, "surface", None)?;
            for clause in body {
                let label = surface_clause_label(clause);
                let cid = format!("{sid}.{label}.{n}", n = next(counter));
                b = b.vertex(&cid, "primitive", None)?;
                b = b.edge(&sid, &cid, "prop", Some(label))?;
            }
            Some(sid)
        }
        Stmt::MappingDecl {
            surface,
            is_bind,
            rules,
            ..
        } => {
            let mid = vertex_id("mapping", surface, counter);
            b = b.vertex(&mid, "mapping", None)?;
            let sid = vertex_id_for_named("surface", surface);
            if !b.has_vertex(&sid) {
                b = b.vertex(&sid, "surface", None)?;
            }
            b = b.edge(&mid, &sid, "target", Some(surface.as_str()))?;
            b = b.constraint(&mid, "bind", if *is_bind { "true" } else { "false" });
            for (i, _rule) in rules.iter().enumerate() {
                let rid = format!("{mid}.rule.{i}");
                b = b.vertex(&rid, "primitive", None)?;
                b = b.edge(&mid, &rid, "rule", None)?;
            }
            Some(mid)
        }
        Stmt::TransformDecl { name, body, .. } => {
            let lid = vertex_id("transform", name, counter);
            b = b.vertex(&lid, "transform", None)?;
            match body {
                crate::ast::TransformBody::Short { expr } => {
                    let (nb, cid) = code_vertex(b, lid.as_str(), "body", expr, counter)?;
                    b = nb;
                    b = b.edge(&lid, &cid, "code", Some("body"))?;
                }
                crate::ast::TransformBody::Long {
                    source,
                    target,
                    rules,
                    complement,
                } => {
                    let s_sort = sort_vertex_id(source);
                    let t_sort = sort_vertex_id(target);
                    b = ensure_named_sort(b, &s_sort, sort_ids)?;
                    b = ensure_named_sort(b, &t_sort, sort_ids)?;
                    b = b.edge(&lid, &s_sort, "of-sort", Some("source"))?;
                    b = b.edge(&lid, &t_sort, "of-sort", Some("target"))?;
                    for (i, _r) in rules.iter().enumerate() {
                        let rid = format!("{lid}.rule.{i}");
                        b = b.vertex(&rid, "primitive", None)?;
                        b = b.edge(&lid, &rid, "rule", None)?;
                    }
                    for c in complement {
                        b = ensure_named_sort(b, &sort_vertex_id(c), sort_ids)?;
                        b = b.edge(&lid, &sort_vertex_id(c), "complement", Some(c.as_str()))?;
                    }
                }
            }
            Some(lid)
        }
        Stmt::ImprovDecl { kind, voices, .. } => {
            let iid = vertex_id("improv", kind, counter);
            b = b.vertex(&iid, "improv-kernel", None)?;
            for v in voices {
                let vid = vertex_id_for_named("voice", v);
                if !b.has_vertex(&vid) {
                    b = b.vertex(&vid, "voice", None)?;
                }
                b = b.edge(&iid, &vid, "voice", Some(v.as_str()))?;
            }
            Some(iid)
        }
        Stmt::MacroDecl { name, .. } => {
            let mid = vertex_id("macro", name, counter);
            b = b.vertex(&mid, "macro", None)?;
            Some(mid)
        }
        Stmt::PerformanceMacroDecl {
            name, step, states, ..
        } => {
            let id = vertex_id("performance-macro", name, counter);
            b = b.vertex(&id, "performance-macro", None)?;
            b = b.constraint(&id, "step", step);
            if let Some(states) = states {
                b = b.constraint(&id, "states", &crate::unparse::unparse_expr(states));
            }
            Some(id)
        }
        Stmt::PerformanceRouteDecl {
            source,
            name,
            controls,
            outputs,
            ..
        } => {
            let id = vertex_id("performance-route", name, counter);
            b = b.vertex(&id, "performance-route", None)?;
            b = b.constraint(&id, "input", source);
            for control in controls {
                b = b.constraint(
                    &id,
                    "gesture",
                    &crate::unparse::unparse_performance_control(control),
                );
            }
            for output in outputs {
                b = b.constraint(
                    &id,
                    "lane",
                    &format!(
                        "{} -> {}",
                        output.lane,
                        crate::unparse::unparse_route_target(&output.target)
                    ),
                );
            }
            Some(id)
        }
        Stmt::ModDecl { name, .. } => {
            let mid = vertex_id("mod", name, counter);
            b = b.vertex(&mid, "mod", None)?;
            Some(mid)
        }
        Stmt::SendDecl { name, .. } => {
            let sid = vertex_id("send", name, counter);
            b = b.vertex(&sid, "send", None)?;
            Some(sid)
        }
        Stmt::FxDecl { track, .. } => {
            let fid = vertex_id("fx", track, counter);
            b = b.vertex(&fid, "fx", None)?;
            Some(fid)
        }
        Stmt::SceneDecl { name, .. } => {
            let sid = vertex_id("scene", name, counter);
            b = b.vertex(&sid, "scene", None)?;
            Some(sid)
        }
        Stmt::CueDecl { name, trigger, .. } => {
            let cid = vertex_id("cue", name, counter);
            b = b.vertex(&cid, "cue", None)?;
            let (nb, trg) = code_vertex(b, cid.as_str(), "trigger", trigger, counter)?;
            b = nb;
            b = b.edge(&cid, &trg, "code", Some("trigger"))?;
            Some(cid)
        }
        Stmt::OnCueDecl { name, body, .. } => {
            let cid = vertex_id("on_cue", name, counter);
            b = b.vertex(&cid, "on-cue", None)?;
            let target = vertex_id_for_named("cue", name);
            if !b.has_vertex(&target) {
                b = b.vertex(&target, "cue", None)?;
            }
            b = b.edge(&cid, &target, "target", Some(name.as_str()))?;
            let (nb, body_v) = code_vertex(b, cid.as_str(), "body", body, counter)?;
            b = nb;
            b = b.edge(&cid, &body_v, "code", Some("body"))?;
            Some(cid)
        }
        Stmt::SolverDecl { name, .. } => {
            let sid = vertex_id("solver", name, counter);
            b = b.vertex(&sid, "search-plan", None)?;
            Some(sid)
        }
        Stmt::ConstraintDecl { name, .. } => {
            let cid = vertex_id("constraint", name, counter);
            b = b.vertex(&cid, "constraint", None)?;
            Some(cid)
        }
        Stmt::ZoomBlock { body, .. } => {
            let zid = format!("zoom.{}", next(counter));
            b = b.vertex(&zid, "zoom", None)?;
            for inner in body {
                let (nb, _) = denote_stmt(b, inner, Some(&zid), counter, sort_ids)?;
                b = nb;
            }
            Some(zid)
        }
        Stmt::HookDecl { event, body, .. } => {
            let hid = vertex_id("hook", event.trim_start_matches('@'), counter);
            b = b.vertex(&hid, "hook", None)?;
            for inner in body {
                let (nb, _) = denote_stmt(b, inner, Some(&hid), counter, sort_ids)?;
                b = nb;
            }
            Some(hid)
        }
        Stmt::AlbumDecl { name, .. } => {
            let aid = vertex_id("album", name, counter);
            b = b.vertex(&aid, "album", None)?;
            Some(aid)
        }
        Stmt::ImportDecl { source, alias, .. } => {
            let iid = format!("import.{}", source.replace(['/', '\''], "."));
            if !b.has_vertex(&iid) {
                b = b.vertex(&iid, "import", None)?;
            }
            if !alias.is_empty() {
                b = b.constraint(&iid, "alias", alias.as_str());
            }
            Some(iid)
        }
        Stmt::ExportDecl { names, .. } => {
            let mut last: Option<String> = None;
            for n in names {
                let eid = format!("export.{n}");
                if !b.has_vertex(&eid) {
                    b = b.vertex(&eid, "export", None)?;
                }
                last = Some(eid);
            }
            last
        }
        Stmt::LetDecl { name, value, .. } => {
            let lid = vertex_id("let", name, counter);
            b = b.vertex(&lid, "let", None)?;
            let (nb, cid) = code_vertex(b, lid.as_str(), "value", value, counter)?;
            b = nb;
            b = b.edge(&lid, &cid, "code", Some("value"))?;
            Some(lid)
        }
        Stmt::UseDecl(package_use) => {
            let package = package_use.package.join(".");
            let uid = format!("package-use.{package}");
            if !b.has_vertex(&uid) {
                b = b.vertex(&uid, "package-use", None)?;
            }
            if !package_use.alias.is_empty() {
                b = b.constraint(&uid, "alias", &package_use.alias);
            }
            for exposed in &package_use.exposing {
                b = b.constraint(&uid, "exposing", exposed);
            }
            Some(uid)
        }
        Stmt::ModuleSignatureDecl { name, members, .. } => {
            let id = vertex_id("module-signature", name, counter);
            b = b.vertex(&id, "module", None)?;
            for member in members {
                b = b.constraint(
                    &id,
                    &member.name,
                    &crate::unparse::unparse_type_expr(&member.annotation),
                );
            }
            Some(id)
        }
        Stmt::ModuleApplyDecl {
            name,
            functor,
            arguments,
            ..
        } => {
            let id = vertex_id("module-application", name, counter);
            b = b.vertex(&id, "module", None)?;
            b = b.constraint(&id, "functor", functor);
            b = b.constraint(&id, "arguments", &arguments.join(","));
            Some(id)
        }
        Stmt::TypeSignatureDecl {
            name,
            annotation,
            effects,
            effect_tail,
            ..
        } => {
            let sid = vertex_id("type-signature", name, counter);
            b = b.vertex(&sid, "type-signature", None)?;
            b = b.constraint(&sid, "type", &crate::unparse::unparse_type_expr(annotation));
            if let Some(row) = effects {
                b = b.constraint(&sid, "effects", &row.join(","));
                if effect_tail.is_some() {
                    b = b.constraint(
                        &sid,
                        "open-effects",
                        &crate::unparse::unparse_effect_row(row, effect_tail.as_ref()),
                    );
                }
            }
            Some(sid)
        }
        Stmt::EffectDecl {
            instance,
            operation,
            parameters,
            result,
            elaborator,
            ..
        } => {
            let id = vertex_id(
                "effect-operation",
                &format!("{instance}.{operation}"),
                counter,
            );
            b = b.vertex(&id, "effect-operation", None)?;
            for parameter in parameters {
                b = b.constraint(
                    &id,
                    "parameter",
                    &crate::unparse::unparse_type_expr(parameter),
                );
            }
            b = b.constraint(&id, "result", &crate::unparse::unparse_type_expr(result));
            if let Some(name) = elaborator {
                b = b.constraint(&id, "elaborator", name);
            }
            Some(id)
        }
        Stmt::EffectLawDecl {
            instance,
            name,
            left,
            right,
            ..
        } => {
            let id = vertex_id("effect-law", &format!("{instance}.{name}"), counter);
            b = b.vertex(&id, "effect-law", None)?;
            b = b.constraint(&id, "left", left);
            b = b.constraint(&id, "right", right);
            Some(id)
        }
        Stmt::LensLawCheck {
            name,
            wholes,
            parts,
            ..
        } => {
            let id = vertex_id("lens-law-check", name, counter);
            b = b.vertex(&id, "lens-law-check", None)?;
            b = b.constraint(&id, "lens", name);
            b = b.constraint(&id, "wholes", &crate::unparse::unparse_expr(wholes));
            b = b.constraint(&id, "parts", &crate::unparse::unparse_expr(parts));
            Some(id)
        }
        Stmt::HandlerLawCheck {
            instance,
            name,
            handler,
            domains,
            ..
        } => {
            let id = vertex_id("handler-law-check", &format!("{instance}.{name}"), counter);
            b = b.vertex(&id, "handler-law-check", None)?;
            b = b.constraint(&id, "handler", handler);
            for domain in domains {
                b = b.constraint(&id, "domain", &crate::unparse::unparse_expr(domain));
            }
            Some(id)
        }
        Stmt::ValueDecl {
            name,
            params,
            value,
            ..
        } => {
            let vid = vertex_id("value", name, counter);
            b = b.vertex(&vid, "value", None)?;
            for param in params {
                b = b.constraint(&vid, "param", &param.name);
            }
            let expression =
                serde_json::to_value(value).map_err(|error| DenoteError::Internal {
                    detail: format!("expression serialization failed: {error}"),
                })?;
            let (next, _) = expression_value_vertex_at(
                b,
                &vid,
                "expression-value",
                "value",
                &expression,
                Some(format!("{vid}.expression")),
                true,
            )?;
            b = next;
            Some(vid)
        }
        Stmt::Directive { name, value, .. } => {
            let did = vertex_id("directive", name.trim_start_matches('@'), counter);
            b = b.vertex(&did, "directive", None)?;
            let (nb, cid) = code_vertex(b, did.as_str(), "value", value, counter)?;
            b = nb;
            b = b.edge(&did, &cid, "code", Some("value"))?;
            Some(did)
        }
        Stmt::GroupDecl { name, members, .. } => {
            let gid = vertex_id("group", name, counter);
            b = b.vertex(&gid, "group", None)?;
            for m in members {
                b = b.constraint(&gid, "member", m.as_str());
            }
            Some(gid)
        }
        Stmt::SendRoute {
            source,
            return_name,
            ..
        } => {
            let id = vertex_id("send_route", &format!("{source}__{return_name}"), counter);
            b = b.vertex(&id, "send-route", None)?;
            b = b.constraint(&id, "source", source.as_str());
            b = b.constraint(&id, "return", return_name.as_str());
            Some(id)
        }
        Stmt::TempoEvent { at_bar, .. } => {
            // Tempo events denote as a `tempo` vertex tagged with the
            // bar position; the kind discriminator and curve are
            // carried by the AST and consumed by the runtime layer.
            let tid = vertex_id("tempo", &format!("bar-{at_bar}"), counter);
            b = b.vertex(&tid, "tempo", None)?;
            Some(tid)
        }
        Stmt::ClickDecl { enabled, .. } => {
            let did = vertex_id(
                "directive",
                if *enabled { "click_on" } else { "click_off" },
                counter,
            );
            b = b.vertex(&did, "directive", None)?;
            Some(did)
        }
        Stmt::CountInDecl { bars, .. } => {
            let did = vertex_id("directive", &format!("count_in_{bars}"), counter);
            b = b.vertex(&did, "directive", None)?;
            Some(did)
        }
        Stmt::MidiClockDecl { body, .. } => {
            // Identify each midi-clock decl by a stable suffix so
            // multiple settings get distinct vertices.
            let suffix = match body {
                crate::ast::MidiClockBody::Role { role, .. } => match role {
                    crate::ast::MidiClockRole::Master => "master",
                    crate::ast::MidiClockRole::Slave => "slave",
                },
                crate::ast::MidiClockBody::SendTransport { .. } => "send-transport",
                crate::ast::MidiClockBody::PllBandwidth { .. } => "pll-bandwidth",
                crate::ast::MidiClockBody::OffsetMs { .. } => "offset-ms",
            };
            let mid = vertex_id("midi-clock", suffix, counter);
            b = b.vertex(&mid, "midi-clock", None)?;
            Some(mid)
        }
        Stmt::ParamMapping {
            host, param, expr, ..
        } => {
            let pid = vertex_id("param", &format!("{host}.{param}"), counter);
            b = b.vertex(&pid, "param-mapping", None)?;
            let host_vid = vertex_id_for_named("bus", host);
            if !b.has_vertex(&host_vid) {
                b = b.vertex(&host_vid, "bus", None)?;
            }
            b = b.edge(&pid, &host_vid, "host", Some(param.as_str()))?;
            let (nb, cid) = code_vertex(b, pid.as_str(), "expr", expr, counter)?;
            b = nb;
            b = b.edge(&pid, &cid, "code", Some("expr"))?;
            Some(pid)
        }
        Stmt::InputDecl { name, port, .. } => {
            let iid = vertex_id("input", name, counter);
            b = b.vertex(&iid, "midi-input", None)?;
            // Edge to a vertex representing the OS port; the bridge
            // surface can render port as a stable side resource.
            let port_id = format!("midi-port.{port}");
            if !b.has_vertex(&port_id) {
                b = b.vertex(&port_id, "midi-port", None)?;
            }
            b = b.edge(&iid, &port_id, "port", Some(port.as_str()))?;
            Some(iid)
        }
        Stmt::RouteDecl {
            source,
            target,
            mapping,
            ..
        } => {
            let rid = vertex_id("route", source, counter);
            b = b.vertex(&rid, "midi-route", None)?;
            if let Some(mapping) = mapping {
                b = b.constraint(&rid, "mapping", mapping);
            }
            // Source edge: an input vertex (lazy-create if absent so
            // forward-declared routes still denote).
            let src_id = vertex_id_for_named("input", source);
            if !b.has_vertex(&src_id) {
                b = b.vertex(&src_id, "midi-input", None)?;
            }
            b = b.edge(&rid, &src_id, "source", Some(source.as_str()))?;
            // Target edge: shape depends on destination kind. Keep the
            // edge labels stable so downstream transformations can pattern-
            // match on them.
            let (target_label, target_id, edge_label) = match target {
                crate::ast::RouteTarget::Bus { name } => {
                    ("bus".to_owned(), vertex_id_for_named("bus", name), "bus")
                }
                crate::ast::RouteTarget::Param { host, name } => (
                    "param".to_owned(),
                    vertex_id_for_named("param", &format!("{host}.{name}")),
                    "param",
                ),
                crate::ast::RouteTarget::Command { name } => (
                    format!("command:{name}"),
                    format!("command.{name}"),
                    "command",
                ),
                crate::ast::RouteTarget::Scene { index } => {
                    (format!("scene:{index}"), format!("scene.{index}"), "scene")
                }
                crate::ast::RouteTarget::SceneBank { scenes } => {
                    let key = format!("scene-bank:{}:{scenes:?}", scenes.len());
                    (key.clone(), key, "scene")
                }
                crate::ast::RouteTarget::LaunchClip { track, scene } => (
                    format!("launch:{track}:{scene}"),
                    format!("launch.{track}.{scene}"),
                    "launch",
                ),
            };
            if !b.has_vertex(&target_id) {
                b = b.vertex(&target_id, "midi-target", None)?;
            }
            b = b.edge(&rid, &target_id, edge_label, Some(target_label.as_str()))?;
            Some(rid)
        }
    };
    if let (Some(parent_id), Some(child_id)) = (parent, top.as_deref()) {
        b = b.edge(parent_id, child_id, "body", None)?;
    }
    Ok((b, top))
}

fn denote_field_sort(
    mut b: SchemaBuilder,
    field_id: &str,
    sort: &SortExpr,
    sort_ids: &mut BTreeSet<String>,
    counter: &mut u64,
) -> Result<SchemaBuilder, DenoteError> {
    let (nb, sid) = ensure_sort(b, sort, sort_ids, counter)?;
    b = nb;
    b = b.edge(
        field_id,
        &sid,
        "of-sort",
        Some(unparse_sort_expr(sort).as_str()),
    )?;
    Ok(b)
}

#[allow(clippy::only_used_in_recursion)]
fn ensure_sort(
    mut b: SchemaBuilder,
    sort: &SortExpr,
    sort_ids: &mut BTreeSet<String>,
    counter: &mut u64,
) -> Result<(SchemaBuilder, String), DenoteError> {
    let id = sort_vertex_id(&unparse_sort_expr(sort));
    if sort_ids.insert(id.clone()) {
        b = b.vertex(&id, "sort", None)?;
        if let SortExpr::Index { params, .. } = sort {
            for p in params {
                let (nb, pid) = ensure_sort(b, p, sort_ids, counter)?;
                b = nb;
                b = b.edge(&id, &pid, "param", None)?;
            }
        }
    }
    Ok((b, id))
}

fn ensure_named_sort(
    mut b: SchemaBuilder,
    id: &str,
    sort_ids: &mut BTreeSet<String>,
) -> Result<SchemaBuilder, DenoteError> {
    if sort_ids.insert(id.to_owned()) && !b.has_vertex(id) {
        b = b.vertex(id, "sort", None)?;
    }
    Ok(b)
}

fn code_vertex(
    mut b: SchemaBuilder,
    parent: &str,
    label: &str,
    expr: &Expr,
    counter: &mut u64,
) -> Result<(SchemaBuilder, String), DenoteError> {
    let cid = format!("{parent}.code.{label}.{n}", n = next(counter));
    b = b.vertex(&cid, "code", None)?;
    b = b.constraint(&cid, "source", &unparse_expr(expr));
    Ok((b, cid))
}

fn expression_value_vertex_at(
    mut b: SchemaBuilder,
    parent: &str,
    edge_kind: &str,
    edge_label: &str,
    value: &serde_json::Value,
    fixed_id: Option<String>,
    is_root: bool,
) -> Result<(SchemaBuilder, String), DenoteError> {
    let id = fixed_id.unwrap_or_else(|| {
        if matches!(value, serde_json::Value::Array(_)) && edge_kind == "value" {
            unique_vertex_id(&b, &format!("{parent}.{}.array", schema_name(edge_kind)))
        } else {
            unique_expression_id(&b, parent, edge_kind, value)
        }
    });
    let kind = if is_root {
        "expression"
    } else {
        match value {
            serde_json::Value::Object(_) => "expression-object",
            serde_json::Value::Array(_) => "expression-array",
            serde_json::Value::String(_) => "expression-string",
            serde_json::Value::Number(_) => "expression-number",
            serde_json::Value::Bool(_) => "expression-boolean",
            serde_json::Value::Null => "expression-null",
        }
    };
    b = b.vertex(&id, kind, None)?;
    b = b.edge(parent, &id, edge_kind, Some(edge_label))?;

    match value {
        serde_json::Value::Object(fields) => {
            for (name, field_value) in fields {
                let field_id = unique_vertex_id(&b, &format!("{id}.field.{}", schema_name(name)));
                b = b.vertex(&field_id, "expression-field", None)?;
                b = b.constraint(&field_id, "name", name);
                b = b.edge(&id, &field_id, "field", Some(name))?;
                let (next, _) = expression_value_vertex_at(
                    b,
                    &field_id,
                    "value",
                    "value",
                    field_value,
                    None,
                    false,
                )?;
                b = next;
            }
        }
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                let (next, _) = expression_value_vertex_at(
                    b,
                    &id,
                    "item",
                    &index.to_string(),
                    item,
                    None,
                    false,
                )?;
                b = next;
            }
        }
        serde_json::Value::String(string) => {
            b = b.constraint(&id, "string", string);
        }
        serde_json::Value::Number(number) => {
            b = b.constraint(&id, "number", &number.to_string());
        }
        serde_json::Value::Bool(boolean) => {
            b = b.constraint(&id, "boolean", &boolean.to_string());
        }
        serde_json::Value::Null => {
            b = b.constraint(&id, "null", "null");
        }
    }

    Ok((b, id))
}

fn unique_expression_id(
    b: &SchemaBuilder,
    parent: &str,
    role: &str,
    value: &serde_json::Value,
) -> String {
    let canonical = serde_json::to_vec(value)
        .expect("serializing an in-memory JSON value to bytes cannot fail");
    let digest = SemanticId::from_canonical_slice(EXPRESSION_NODE_DOMAIN, &canonical).to_string();
    let digest = digest.strip_prefix("sid1:").unwrap_or(&digest);
    unique_vertex_id(b, &format!("{parent}.{}.{}", schema_name(role), digest))
}

fn unique_vertex_id(b: &SchemaBuilder, base: &str) -> String {
    if !b.has_vertex(base) {
        return base.to_owned();
    }
    let mut duplicate = 2_u64;
    loop {
        let candidate = format!("{base}.duplicate.{duplicate}");
        if !b.has_vertex(&candidate) {
            return candidate;
        }
        duplicate += 1;
    }
}

fn schema_name(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn attach_attrs(
    mut b: SchemaBuilder,
    parent: &str,
    attrs: &[AttrEntry],
) -> Result<SchemaBuilder, DenoteError> {
    for a in attrs {
        let aid = format!("{parent}.attr.{}", a.key);
        if !b.has_vertex(&aid) {
            b = b.vertex(&aid, "primitive", None)?;
        }
        b = b.edge(parent, &aid, "prop", Some(a.key.as_str()))?;
        b = b.constraint(&aid, "value", &attr_value_string(&a.value));
    }
    Ok(b)
}

fn attr_value_string(v: &AttrValue) -> String {
    match v {
        AttrValue::Integer(i) => i.to_string(),
        AttrValue::Float(f) => format!("{f}"),
        AttrValue::String(s) => format!("'{s}'"),
        AttrValue::Bare(i) => i.clone(),
    }
}

fn surface_clause_label(clause: &crate::ast::SurfaceClause) -> &'static str {
    match clause {
        crate::ast::SurfaceClause::Layout { .. } => "layout",
        crate::ast::SurfaceClause::ControlProtocol { .. } => "control_protocol",
        crate::ast::SurfaceClause::Caps { .. } => "caps",
    }
}

fn vertex_id(kind: &str, name: &str, counter: &mut u64) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let _ = counter; // Source names are unique; synthetic names do not use this counter.
    format!("{kind}.{cleaned}")
}

fn vertex_id_for_named(kind: &str, name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{kind}.{cleaned}")
}

fn sort_vertex_id(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '.' || c == '[' || c == ']' || c == ',' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("sort.{cleaned}")
}

fn next(counter: &mut u64) -> u64 {
    let v = *counter;
    *counter += 1;
    v
}

/// Convenience: like [`denote`] but with a caller-provided protocol.
pub fn denote_with_protocol(prog: &Program, protocol: &Protocol) -> Result<Schema, DenoteError> {
    let mut builder = SchemaBuilder::new(protocol);
    let mut counter: u64 = 0;
    let mut sort_ids: BTreeSet<String> = BTreeSet::new();
    for stmt in &prog.statements {
        let (nb, _) = denote_stmt(builder, stmt, None, &mut counter, &mut sort_ids)?;
        builder = nb;
    }
    Ok(builder.build()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn generic_package_value_is_an_addressable_expression_graph() {
        let program = parse(
            "changes = [\
                tonal.chord(root=:c, quality=:major), \
                tonal.chord(root=:d, quality=:minor)\
            ]\n",
        )
        .unwrap();
        let schema = denote(&program).unwrap();
        let value = "value.changes";
        assert_eq!(schema.vertex(value).unwrap().kind.as_ref(), "value");
        let root_edge = schema
            .outgoing_edges(value)
            .iter()
            .find(|edge| edge.kind.as_str() == "expression-value")
            .unwrap();
        assert_eq!(root_edge.tgt.as_str(), "value.changes.expression");
        assert_eq!(
            schema.vertex(root_edge.tgt.as_ref()).unwrap().kind.as_ref(),
            "expression"
        );
        assert!(
            schema
                .vertices
                .values()
                .filter(|vertex| vertex.kind.as_ref() == "expression-field")
                .count()
                >= 4
        );
    }

    #[test]
    fn formatting_and_unrelated_list_insertion_preserve_expression_node_ids() {
        let first = denote(
            &parse(
                "changes = [tonal.chord(root=:c, quality=:major), tonal.chord(root=:d, quality=:minor)]\n",
            )
            .unwrap(),
        )
        .unwrap();
        let reformatted = denote(
            &parse(
                "changes = [tonal.chord(root=:c,quality=:major),tonal.chord(root=:d,quality=:minor)]\n",
            )
            .unwrap(),
        )
        .unwrap();
        let inserted = denote(
            &parse(
                "changes = [tonal.chord(root=:a, quality=:minor), tonal.chord(root=:c, quality=:major), tonal.chord(root=:d, quality=:minor)]\n",
            )
            .unwrap(),
        )
        .unwrap();

        let first_ids = first
            .vertices
            .keys()
            .filter(|id| id.as_str().starts_with("value.changes"))
            .collect::<BTreeSet<_>>();
        let reformatted_ids = reformatted
            .vertices
            .keys()
            .filter(|id| id.as_str().starts_with("value.changes"))
            .collect::<BTreeSet<_>>();
        assert_eq!(first_ids, reformatted_ids);
        for id in first_ids {
            assert!(
                inserted.vertices.contains_key(id),
                "unrelated insertion renamed {}",
                id.as_str()
            );
        }
    }

    #[test]
    fn generic_transform_terms_denote_as_typed_expression_graphs() {
        let schema = denote(
            &parse("transformed = tonal.chord(root=:c) |> tonal.plr(generator=:parallel)\n")
                .unwrap(),
        )
        .unwrap();
        let value = "value.transformed";
        let expression_edge = schema
            .outgoing_edges(value)
            .iter()
            .find(|edge| edge.kind.as_str() == "expression-value")
            .expect("structural expression edge");
        assert_eq!(expression_edge.tgt.as_str(), "value.transformed.expression");
        assert_eq!(
            schema
                .vertex(expression_edge.tgt.as_ref())
                .unwrap()
                .kind
                .as_str(),
            "expression"
        );
        assert!(
            schema
                .outgoing_edges(value)
                .iter()
                .all(|edge| edge.kind.as_str() != "code"),
            "generic values must not retain an opaque source-code edge"
        );

        let root_fields = schema
            .outgoing_edges(expression_edge.tgt.as_ref())
            .iter()
            .filter(|edge| edge.kind.as_str() == "field")
            .filter_map(|edge| edge.name.as_deref())
            .collect::<BTreeSet<_>>();
        assert_eq!(root_fields, BTreeSet::from(["form", "left", "right"]));

        let strings = schema
            .constraints
            .values()
            .flatten()
            .filter(|constraint| constraint.sort.as_str() == "string")
            .map(|constraint| constraint.value.as_str())
            .collect::<BTreeSet<_>>();
        for expected in ["pipe", "call", "tonal.chord", "tonal.plr", "parallel"] {
            assert!(
                strings.contains(expected),
                "missing addressable expression value {expected}"
            );
        }
    }

    #[test]
    fn record_decl_becomes_record_vertex_with_prop_edges() {
        let prog =
            parse("record Event where\n    t : Tick\n    d : Duration\n    p : Pitch\n").unwrap();
        let s = denote(&prog).unwrap();
        assert!(s.has_vertex("record.Event"));
        assert!(s.has_vertex("record.Event.t"));
        assert!(s.has_vertex("sort.Tick"));
        // The record's `prop` edge to its field carries the field name.
        let between = s.edges_between("record.Event", "record.Event.t");
        assert!(between.iter().any(|e| e.kind == "prop"));
    }

    #[test]
    fn module_decl_with_extends_emits_extends_edge() {
        let prog = parse("module Mode extends Base exports a where\n    let x = 1\n").unwrap();
        let s = denote(&prog).unwrap();
        assert!(s.has_vertex("module.Mode"));
        assert!(s.has_vertex("sort.Base"));
        assert!(
            s.edges_between("module.Mode", "sort.Base")
                .iter()
                .any(|e| e.kind == "extends"),
            "extends edge missing"
        );
    }

    #[test]
    fn bus_decl_emits_target_edge_with_value_label() {
        let prog = parse("bus drums : midi 'Drum Bus'\n").unwrap();
        let s = denote(&prog).unwrap();
        let edges = s.outgoing_edges("bus.drums");
        let has_target = edges
            .iter()
            .any(|e| e.kind == "target" && e.name.as_deref() == Some("Drum Bus"));
        assert!(has_target, "target edge to Drum Bus missing");
    }

    #[test]
    fn voice_decl_carries_code_vertex_with_unparsed_source() {
        let prog = parse("voice kick on drums = \"bd ~ bd ~\"\n").unwrap();
        let s = denote(&prog).unwrap();
        assert!(s.has_vertex("voice.kick"));
        let code = s
            .outgoing_edges("voice.kick")
            .iter()
            .find(|e| e.kind == "code")
            .expect("voice has code edge");
        let v = s.vertex(code.tgt.as_ref()).expect("code vertex");
        assert_eq!(v.kind.as_ref(), "code");
    }

    #[test]
    fn module_body_contains_its_inner_statements() {
        let prog = parse("module M where\n    let x = 1\n    let y = 2\n").unwrap();
        let s = denote(&prog).unwrap();
        let outgoing = s.outgoing_edges("module.M");
        let body_targets: Vec<&str> = outgoing
            .iter()
            .filter(|e| e.kind == "body")
            .map(|e| e.tgt.as_ref())
            .collect();
        assert!(
            body_targets.contains(&"let.x"),
            "let.x missing from body: {body_targets:?}"
        );
        assert!(
            body_targets.contains(&"let.y"),
            "let.y missing from body: {body_targets:?}"
        );
    }

    #[test]
    fn sort_index_chain_creates_param_edges() {
        let prog = parse("record Box where\n    held : Pattern[Pitch]\n").unwrap();
        let s = denote(&prog).unwrap();
        let pid = "sort.Pattern[Pitch]";
        assert!(s.has_vertex(pid), "indexed sort vertex missing");
        let edges = s.outgoing_edges(pid);
        assert!(
            edges
                .iter()
                .any(|e| e.kind == "param" && e.tgt.as_ref() == "sort.Pitch"),
            "param edge to inner sort missing"
        );
    }
}
