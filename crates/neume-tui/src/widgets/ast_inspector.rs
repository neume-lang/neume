//! AST inspector pane.
//!
//! Renders the walked program as a tree using `tui-tree-widget`. Each
//! statement is one top-level branch; expression bodies fold inside.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph};

use neume_dsl::{Program, Stmt};

use crate::app::{App, Focus};
use crate::theme::Role;

/// Render the AST inspector as an indented outline. We deliberately
/// render the panel ourselves rather than reach through
/// `tui_tree_widget` so the surrounding `ratatui` block and the inner
/// content share one style universe.
pub fn draw(frame: &mut Frame<'_>, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let focused = matches!(app.focus, Focus::Ast);
    let border_style = if focused {
        theme.style(Role::BorderActive)
    } else {
        theme.style(Role::BorderInactive)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(border_style)
        .title(" ast / outline ")
        .title_style(theme.style(Role::Section));

    let lines: Vec<Line<'static>> = match app.snapshot.program.as_ref() {
        Some(prog) => program_to_lines(prog, theme),
        None => vec![Line::from(ratatui::text::Span::styled(
            "(no program loaded)".to_owned(),
            theme.style(Role::ForegroundDim),
        ))],
    };
    let visible_rows = usize::from(area.height.saturating_sub(2)).max(1);
    let max_scroll = lines.len().saturating_sub(visible_rows);
    app.ast_scroll = app.ast_scroll.min(max_scroll);
    let scroll = u16::try_from(app.ast_scroll).unwrap_or(u16::MAX);
    frame.render_widget(Paragraph::new(lines).block(block).scroll((scroll, 0)), area);
}

fn program_to_lines(prog: &Program, theme: &crate::theme::Theme) -> Vec<Line<'static>> {
    let mut lines = Vec::new();

    // Pass 1: directives + theory declarations stay flat at the top
    // since they're file-scope.
    for stmt in &prog.statements {
        if matches!(stmt, Stmt::Directive { .. } | Stmt::TheoryDecl { .. }) {
            push_tree_line(&mut lines, 0, stmt, theme);
        }
    }

    // Pass 2: build a bus -> {params, voices} index so each bus
    // groups its routed children underneath it as a nested branch.
    let mut bus_order: Vec<String> = Vec::new();
    for stmt in &prog.statements {
        match stmt {
            Stmt::BusDecl { name, .. } | Stmt::InstrumentDecl { name, .. } => {
                bus_order.push(name.clone());
            }
            _ => {}
        }
    }
    let bus_set: std::collections::HashSet<&str> = bus_order.iter().map(String::as_str).collect();

    for bus_name in &bus_order {
        if let Some(bus_stmt) = prog.statements.iter().find(|s| {
            matches!(
                s,
                Stmt::BusDecl { name, .. } | Stmt::InstrumentDecl { name, .. }
                    if name == bus_name
            )
        }) {
            push_tree_line(&mut lines, 0, bus_stmt, theme);
        }
        // Params targeting this bus.
        for stmt in &prog.statements {
            if let Stmt::ParamMapping { host, .. } = stmt
                && host == bus_name
            {
                push_tree_line(&mut lines, 1, stmt, theme);
            }
        }
        // Voices routed to this bus.
        for stmt in &prog.statements {
            if let Stmt::VoiceDecl { bus, .. } = stmt
                && bus == bus_name
            {
                push_tree_line(&mut lines, 1, stmt, theme);
            }
        }
    }

    // Pass 3: sends + devices + sections + scenes + cues + transforms +
    // modulations + macros + improv + hooks + lets + everything that
    // isn't a directive or already accounted for under a bus.
    for stmt in &prog.statements {
        match stmt {
            Stmt::Directive { .. }
            | Stmt::TheoryDecl { .. }
            | Stmt::BusDecl { .. }
            | Stmt::InstrumentDecl { .. } => {}
            Stmt::ParamMapping { host, .. } if bus_set.contains(host.as_str()) => {}
            Stmt::VoiceDecl { bus, .. } if bus_set.contains(bus.as_str()) => {}
            other => push_tree_line(&mut lines, 0, other, theme),
        }
    }

    if lines.is_empty() {
        lines.push(Line::from(ratatui::text::Span::styled(
            "(empty program)".to_owned(),
            theme.style(Role::ForegroundDim),
        )));
    }
    lines
}

fn push_tree_line(
    lines: &mut Vec<Line<'static>>,
    depth: usize,
    stmt: &Stmt,
    theme: &crate::theme::Theme,
) {
    let (glyph, role) = stmt_decoration(stmt);
    let label = stmt_label(stmt);
    // Two spaces per indent level; tree branches drawn with box
    // characters that match common Ableton / IDE tree views.
    let mut prefix = String::new();
    for _ in 0..depth.saturating_sub(1) {
        prefix.push_str("  ");
    }
    if depth > 0 {
        prefix.push_str("└─ ");
    } else {
        prefix.push(' ');
    }
    lines.push(Line::from(vec![
        ratatui::text::Span::styled(prefix, theme.style(Role::ForegroundDim)),
        ratatui::text::Span::styled(format!("{glyph} "), theme.style(role)),
        ratatui::text::Span::styled(label, theme.style(Role::Foreground)),
    ]));
}

fn stmt_decoration(stmt: &Stmt) -> (&'static str, Role) {
    match stmt {
        Stmt::VoiceDecl { .. } | Stmt::InlineVoiceDecl { .. } | Stmt::RoleVoicesDecl { .. } => {
            ("♪", Role::Voice)
        }
        Stmt::SectionDecl { .. } => ("▦", Role::Section),
        Stmt::LoopDecl { .. } => ("⟳", Role::Section),
        Stmt::TransformDecl { .. } => ("~", Role::Transform),
        Stmt::UseDecl(_)
        | Stmt::TypeSignatureDecl { .. }
        | Stmt::EffectDecl { .. }
        | Stmt::EffectLawDecl { .. }
        | Stmt::HandlerLawCheck { .. }
        | Stmt::LensLawCheck { .. }
        | Stmt::ModuleSignatureDecl { .. }
        | Stmt::ModuleApplyDecl { .. }
        | Stmt::ImprovDecl { .. }
        | Stmt::ValueDecl { .. } => ("λ", Role::Kernel),
        Stmt::BusDecl { .. }
        | Stmt::InstrumentDecl { .. }
        | Stmt::DeviceDecl { .. }
        | Stmt::SendDecl { .. }
        | Stmt::FxDecl { .. } => ("▸", Role::Device),
        Stmt::Directive { .. } | Stmt::HookDecl { .. } => ("@", Role::Clock),
        _ => ("·", Role::ForegroundDim),
    }
}

fn stmt_label(stmt: &Stmt) -> String {
    match stmt {
        Stmt::Directive { name, .. } => format!("@{name}"),
        Stmt::TheoryDecl { axis, .. } => format!("theory {axis}"),
        Stmt::BusDecl { name, .. } => format!("bus {name}"),
        Stmt::InstrumentDecl {
            name, percussion, ..
        } => format!(
            "{} {name}",
            if *percussion {
                "percussion"
            } else {
                "instrument"
            }
        ),
        Stmt::VoiceDecl { name, bus, .. } => format!("voice {name} on {bus}"),
        Stmt::InlineVoiceDecl {
            name, percussion, ..
        } => format!(
            "voice {name} with {}",
            if *percussion { "kit" } else { "synth" }
        ),
        Stmt::RoleVoicesDecl {
            scheme, bindings, ..
        } => format!("voices using {scheme} ({} roles)", bindings.len()),
        Stmt::SectionDecl { name, .. } => format!("section '{name}'"),
        Stmt::LoopDecl { name, .. } => format!("loop '{name}'"),
        Stmt::ImprovDecl { kind, voices, .. } => {
            format!("improv {kind} on {}", voices.join(", "))
        }
        Stmt::TransformDecl { name, .. } => format!("transform {name}"),
        Stmt::LetDecl { name, .. } => format!("let {name}"),
        Stmt::UseDecl(package_use) => {
            let package = package_use.package.join(".");
            let alias = if package_use.alias.is_empty() {
                String::new()
            } else {
                format!(" as {}", package_use.alias)
            };
            let exposing = if package_use.exposing.is_empty() {
                String::new()
            } else {
                format!(" exposing [{}]", package_use.exposing.join(", "))
            };
            format!("use {package}{alias}{exposing}")
        }
        Stmt::TypeSignatureDecl { .. }
        | Stmt::EffectDecl { .. }
        | Stmt::EffectLawDecl { .. }
        | Stmt::HandlerLawCheck { .. }
        | Stmt::LensLawCheck { .. } => neume_dsl::unparse::unparse_stmt(stmt),
        Stmt::ValueDecl { name, params, .. } => {
            if params.is_empty() {
                format!("value {name}")
            } else {
                format!(
                    "value {name}({})",
                    params
                        .iter()
                        .map(|param| param.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        Stmt::ImportDecl { source, .. } => format!("import {source}"),
        Stmt::ExportDecl { names, .. } => format!("export {}", names.join(", ")),
        Stmt::ModuleDecl {
            name, signature, ..
        } => signature.as_ref().map_or_else(
            || format!("module {name}"),
            |signature| format!("module {name} : {signature}"),
        ),
        Stmt::ModuleSignatureDecl { name, .. } => format!("signature {name}"),
        Stmt::ModuleApplyDecl {
            name,
            functor,
            arguments,
            ..
        } => {
            format!("module {name} = {functor}({})", arguments.join(", "))
        }
        Stmt::CueDecl { name, .. } => format!("cue '{name}'"),
        Stmt::OnCueDecl { name, .. } => format!("on cue '{name}'"),
        Stmt::SolverDecl { name, .. } => format!("solver {name}"),
        Stmt::ConstraintDecl { name, .. } => format!("constraint {name}"),
        Stmt::ZoomBlock { .. } => "zoom ...".to_owned(),
        Stmt::HookDecl { event, .. } => format!("hook {event}"),
        Stmt::AlbumDecl { name, .. } => format!("album {name}"),
        Stmt::MacroDecl { name, .. } | Stmt::PerformanceMacroDecl { name, .. } => {
            format!("macro {name}")
        }
        Stmt::ModDecl { name, .. } => format!("mod {name}"),
        Stmt::SendDecl { name, .. } => format!("send {name}"),
        Stmt::FxDecl { track, .. } => format!("fx {track}"),
        Stmt::SceneDecl { name, .. } => format!("scene '{name}'"),
        Stmt::DeviceDecl { name, .. } => format!("device {name}"),
        Stmt::SurfaceDecl { name, .. } => format!("surface {name}"),
        Stmt::MappingDecl { surface, .. } => format!("mapping {surface}"),
        Stmt::RecordDecl { name, .. } => format!("record {name}"),
        Stmt::ParamMapping { host, param, .. } => format!("param {host}.{param}"),
        Stmt::GroupDecl {
            name,
            submix,
            members,
            ..
        } => {
            let tag = if *submix { "group submix" } else { "group" };
            format!("{tag} {name} {{ {} }}", members.join(" "))
        }
        Stmt::SendRoute {
            source,
            return_name,
            ..
        } => {
            format!("send {source} -> {return_name}")
        }
        Stmt::TempoEvent { at_bar, kind, .. } => match kind {
            neume_dsl::ast::TempoKind::Set { bpm } => {
                format!("tempo at bar {at_bar} = {bpm}")
            }
            neume_dsl::ast::TempoKind::Ramp { target_bpm, .. } => {
                format!("tempo at bar {at_bar} ramp to {target_bpm}")
            }
        },
        Stmt::ClickDecl { enabled, .. } => {
            format!("@click {}", if *enabled { "on" } else { "off" })
        }
        Stmt::CountInDecl { bars, .. } => format!("@count-in {bars} bars"),
        Stmt::InputDecl { name, port, .. } => format!("input {name} : midi '{port}'"),
        Stmt::RouteDecl { source, .. } => format!("route {source}"),
        Stmt::PerformanceRouteDecl { source, name, .. } => format!("route {source} → macro {name}"),
        Stmt::MidiClockDecl { body, .. } => match body {
            neume_dsl::ast::MidiClockBody::Role { role, port } => {
                let r = match role {
                    neume_dsl::ast::MidiClockRole::Master => "master",
                    neume_dsl::ast::MidiClockRole::Slave => "slave",
                };
                format!("@midi-clock {r} on '{port}'")
            }
            neume_dsl::ast::MidiClockBody::SendTransport { enabled } => {
                format!(
                    "@midi-clock send-transport {}",
                    if *enabled { "on" } else { "off" }
                )
            }
            neume_dsl::ast::MidiClockBody::PllBandwidth { value } => {
                format!("@midi-clock pll-bandwidth {value}")
            }
            neume_dsl::ast::MidiClockBody::OffsetMs { value } => {
                format!("@midi-clock offset-ms {value}")
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn renders_without_panic_empty() {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        terminal.draw(|f| draw(f, f.area(), &mut app)).unwrap();
    }

    #[test]
    fn renders_without_panic_loaded() {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        let _ = app.load_buffer("test", "voice v on drums = \"60 62 64 65\"\n");
        terminal.draw(|f| draw(f, f.area(), &mut app)).unwrap();
    }

    #[test]
    fn applies_and_clamps_vertical_scroll() {
        let backend = TestBackend::new(60, 7);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new();
        let source = (0..12)
            .map(|i| format!("voice v{i} on drums = \"60\""))
            .collect::<Vec<_>>()
            .join("\n");
        app.load_buffer("test", &source).unwrap();
        app.ast_scroll = 4;

        terminal.draw(|f| draw(f, f.area(), &mut app)).unwrap();

        let rendered = terminal.backend().buffer();
        let body = (1..rendered.area().height.saturating_sub(1))
            .map(|y| {
                (0..rendered.area().width)
                    .map(|x| rendered[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!body.contains("voice v0 on drums"));
        assert!(body.contains("voice v4 on drums"));

        app.ast_scroll = usize::MAX;
        terminal.draw(|f| draw(f, f.area(), &mut app)).unwrap();
        assert!(app.ast_scroll < usize::MAX);
    }
}
