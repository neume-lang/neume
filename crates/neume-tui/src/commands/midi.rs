//! MIDI input commands: list available ports, open a port at runtime,
//! add a route, show per-input activity.

use std::sync::Arc;

use anyhow::{anyhow, bail};

use neume_app::actions::ActionId;

use crate::commands::registry::{CommandContext, CommandRegistry};

/// Install every MIDI command into `r`.
pub fn install(r: &mut CommandRegistry) {
    r.register_action(ActionId::MidiInput, Arc::new(midi_input));
    r.register_action(ActionId::MidiRoute, Arc::new(midi_route));
    r.register_action(ActionId::MidiActivity, Arc::new(midi_activity));
}

fn midi_input(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let subcommand = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| anyhow!("usage: :midi-input list | open <substring>"))?;
    match subcommand {
        "list" => {
            let ports = neume_rt::list_input_ports();
            if ports.is_empty() {
                ctx.app
                    .snapshot
                    .push_message("midi-input: no input ports available".to_owned(), false);
            } else {
                ctx.app
                    .snapshot
                    .push_message(format!("midi-input: {}", ports.join(", ")), false);
            }
            Ok(())
        }
        "open" => {
            if args.len() < 2 {
                bail!("usage: :midi-input open <substring>");
            }
            // Runtime hot-open is unsupported, so surface a clear
            // message rather than silently doing nothing.
            ctx.app.snapshot.push_message(
                format!(
                    "midi-input open `{}`: unsupported while the runtime is active; \
                     declare `input <name> : midi '{}'` in the source",
                    args[1], args[1]
                ),
                true,
            );
            Ok(())
        }
        other => bail!("unknown midi-input subcommand `{other}`"),
    }
}

fn midi_route(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    if args.is_empty() {
        bail!("usage: :midi-route <source> [filter] -> <target>");
    }
    let expr = args.join(" ");
    let src = format!("route {expr}\n");
    let program =
        neume_dsl::parse(&src).map_err(|e| anyhow!("could not parse route `{expr}`: {e:?}"))?;
    let mut count = 0_usize;
    for stmt in program.statements {
        if matches!(stmt, neume_dsl::Stmt::PerformanceRouteDecl { .. }) {
            bail!("declare performance macro bindings in the score");
        }
        if let neume_dsl::Stmt::RouteDecl {
            source,
            filter,
            target,
            mapping,
            ..
        } = stmt
        {
            if mapping.is_some() || matches!(target, neume_dsl::ast::RouteTarget::SceneBank { .. })
            {
                bail!("declare routes with using in the score");
            }
            let Some(runtime) = ctx.app.runtime.as_ref() else {
                bail!("runtime not started");
            };
            runtime.add_midi_route(neume_live::InputRoute {
                source: source.clone(),
                filter,
                target,
                cc_map: None,
                cc_state: 0,
                cc_selection: None,
            });
            count += 1;
        }
    }
    if count == 0 {
        bail!("`{expr}` did not yield a route statement");
    }
    ctx.app
        .snapshot
        .push_message(format!("midi-route: added {count} route(s)"), false);
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn midi_activity(ctx: &mut CommandContext<'_>, _args: &[String]) -> Result<(), anyhow::Error> {
    let Some(runtime) = ctx.app.runtime.as_ref() else {
        ctx.app
            .snapshot
            .push_message("midi-activity: runtime not started".to_owned(), true);
        return Ok(());
    };
    let act = runtime.midi_input_activity();
    if act.is_empty() {
        ctx.app
            .snapshot
            .push_message("midi-activity: no inputs declared".to_owned(), false);
        return Ok(());
    }
    let rows: Vec<String> = act
        .into_iter()
        .map(|(name, n)| format!("{name}={n}"))
        .collect();
    ctx.app
        .snapshot
        .push_message(format!("midi-activity: {}", rows.join(", ")), false);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;

    fn registry() -> CommandRegistry {
        let mut r = CommandRegistry::new();
        install(&mut r);
        r
    }

    #[test]
    fn midi_input_list_runs_and_pushes_message() {
        let registry = registry();
        let mut app = App::new();
        let mut ctx = CommandContext { app: &mut app };
        registry
            .dispatch("midi-input list", &mut ctx)
            .expect("dispatch ok");
        assert!(app.snapshot.last_message().is_some());
    }

    #[test]
    fn midi_input_requires_subcommand() {
        let registry = registry();
        let mut app = App::new();
        let mut ctx = CommandContext { app: &mut app };
        let err = registry.dispatch("midi-input", &mut ctx).unwrap_err();
        assert!(err.to_string().contains("usage"));
    }

    #[test]
    fn midi_input_open_surfaces_runtime_message() {
        let registry = registry();
        let mut app = App::new();
        let mut ctx = CommandContext { app: &mut app };
        registry
            .dispatch("midi-input open IAC", &mut ctx)
            .expect("dispatch ok");
        let msg = app.snapshot.last_message().unwrap();
        assert!(msg.text.contains("IAC"));
    }

    #[test]
    fn midi_route_rejects_garbage() {
        let registry = registry();
        let mut app = App::new();
        let mut ctx = CommandContext { app: &mut app };
        // Without a runtime, even valid syntax should error.
        let err = registry
            .dispatch("midi-route blah blah blah blah", &mut ctx)
            .unwrap_err();
        assert!(!err.to_string().is_empty());
    }

    #[test]
    fn midi_activity_no_runtime_pushes_diagnostic() {
        let registry = registry();
        let mut app = App::new();
        let mut ctx = CommandContext { app: &mut app };
        registry
            .dispatch("midi-activity", &mut ctx)
            .expect("dispatch ok");
        let msg = app.snapshot.last_message().unwrap();
        assert!(msg.text.contains("runtime"));
    }
}
