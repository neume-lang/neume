//! Improv-mode commands: transport, launch, mixer, kernel.

use std::sync::Arc;

use anyhow::{anyhow, bail};
use neume_live::LaunchQuantize;

use neume_app::actions::ActionId;

use crate::bridge::live::Command;
use crate::commands::registry::{CommandContext, CommandRegistry};

/// Install every improv command into `r`.
pub fn install(r: &mut CommandRegistry) {
    r.register_action(
        ActionId::Play,
        Arc::new(|ctx, _| {
            ctx.app.snapshot.request_playing(true);
            ctx.app.push_command(Command::Play);
            ctx.app.snapshot.push_message("play", false);
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Stop,
        Arc::new(|ctx, _| {
            ctx.app.snapshot.request_playing(false);
            ctx.app.push_command(Command::Stop);
            ctx.app.snapshot.push_message("stop", false);
            Ok(())
        }),
    );
    // `:rewind`, `:rew`, `:re` -- all aliases for the same handler.
    // Bare form resets to bar 0; `:rewind N` rewinds by N bars from
    // the current position (whichever is later between the audio
    // thread's transport tick and the editor cursor), clamped at 0.
    r.register_action(
        ActionId::Rewind,
        Arc::new(|ctx, args| {
            if let Some(arg) = args.first() {
                let n: u32 = arg.parse().map_err(|e| anyhow!("rewind bars parse: {e}"))?;
                let bar_ticks = neume_core::ticks::BAR;
                let transport_bar =
                    (ctx.app.snapshot.effective_transport_tick().max(0) / bar_ticks) as u32;
                let editor_bar = ctx.app.composition.current_bar;
                let current_bar = transport_bar.max(editor_bar);
                let target_bar = current_bar.saturating_sub(n);
                ctx.app
                    .snapshot
                    .request_transport_tick(neume_core::ticks::Ticks::from(target_bar) * bar_ticks);
                ctx.app.composition.current_bar = target_bar;
                ctx.app.push_command(Command::SeekToBar { bar: target_bar });
                ctx.app
                    .snapshot
                    .push_message(format!("rewind to bar {target_bar}"), false);
                return Ok(());
            }
            ctx.app.snapshot.request_transport_tick(0);
            ctx.app.composition.current_bar = 0;
            ctx.app.push_command(Command::Rewind);
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Seek,
        Arc::new(|ctx, args| {
            let arg = args.first().ok_or_else(|| anyhow!("usage: :seek BAR"))?;
            let bar: u32 = arg.parse().map_err(|e| anyhow!("bar parse: {e}"))?;
            let bar_ticks = neume_core::ticks::BAR;
            ctx.app
                .snapshot
                .request_transport_tick(neume_core::ticks::Ticks::from(bar) * bar_ticks);
            ctx.app.composition.current_bar = bar;
            ctx.app.push_command(Command::SeekToBar { bar });
            ctx.app
                .snapshot
                .push_message(format!("seek to bar {bar}"), false);
            Ok(())
        }),
    );
    // `:ff N` -- fast-forward by N bars. Mirrors `:rewind N` going
    // forward. `:ff` with no argument is invalid (no "all the way
    // to the end" default, since arrangement end depends on the
    // program); the user supplies an explicit count.
    r.register_action(
        ActionId::FastForward,
        Arc::new(|ctx, args| {
            let arg = args
                .first()
                .ok_or_else(|| anyhow!("usage: :ff N   (fast-forward by N bars)"))?;
            let n: u32 = arg.parse().map_err(|e| anyhow!("ff bars parse: {e}"))?;
            let bar_ticks = neume_core::ticks::BAR;
            let transport_bar =
                (ctx.app.snapshot.effective_transport_tick().max(0) / bar_ticks) as u32;
            let editor_bar = ctx.app.composition.current_bar;
            let current_bar = transport_bar.max(editor_bar);
            let target_bar = current_bar.saturating_add(n);
            ctx.app
                .snapshot
                .request_transport_tick(neume_core::ticks::Ticks::from(target_bar) * bar_ticks);
            ctx.app.composition.current_bar = target_bar;
            ctx.app.push_command(Command::SeekToBar { bar: target_bar });
            ctx.app
                .snapshot
                .push_message(format!("fast-forward to bar {target_bar}"), false);
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Bpm,
        Arc::new(|ctx, args| {
            let bpm: f64 = args
                .first()
                .ok_or_else(|| anyhow!("usage: :bpm N"))?
                .parse()
                .map_err(|e| anyhow!("bpm parse: {e}"))?;
            ctx.app.snapshot.request_bpm(bpm);
            ctx.app.push_command(Command::SetBpm(bpm));
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Meter,
        Arc::new(|ctx, args| {
            let spec = args.first().ok_or_else(|| anyhow!("usage: :meter N/M"))?;
            let (n, d) = spec
                .split_once('/')
                .ok_or_else(|| anyhow!("meter must be like 4/4"))?;
            let n: u32 = n.parse().map_err(|e| anyhow!("meter parse: {e}"))?;
            let d: u32 = d.parse().map_err(|e| anyhow!("meter parse: {e}"))?;
            ctx.app.snapshot.transport.beats_per_bar = n;
            ctx.app.snapshot.transport.beat_unit = d;
            ctx.app.push_command(Command::SetMeter(n, d));
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Quantize,
        Arc::new(|ctx, args| {
            let raw = args
                .first()
                .ok_or_else(|| anyhow!("usage: :quantize none|1/16|1/4|1/2|1"))?;
            let q = parse_quantize(raw)?;
            ctx.app.improv.quantize = q;
            ctx.app.push_command(Command::SetLaunchQuantize(q));
            Ok(())
        }),
    );
    r.register_action(ActionId::Launch, Arc::new(launch));
    r.register_action(ActionId::Rec, Arc::new(rec));
    r.register_action(
        ActionId::Mute,
        Arc::new(|ctx, args| {
            let track = parse_track(args, ctx)?;
            ctx.app.push_command(Command::ToggleMute { track });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Solo,
        Arc::new(|ctx, args| {
            let track = parse_track(args, ctx)?;
            ctx.app.push_command(Command::ToggleSolo { track });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Vol,
        Arc::new(|ctx, args| {
            if args.len() < 2 {
                bail!("usage: :vol TRACK DB");
            }
            let track = parse_track(&args[..1], ctx)?;
            let db: f32 = args[1].parse().map_err(|e| anyhow!("db parse: {e}"))?;
            ctx.app.push_command(Command::SetVolume { track, db });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Pan,
        Arc::new(|ctx, args| {
            if args.len() < 2 {
                bail!("usage: :pan TRACK PAN");
            }
            let track = parse_track(&args[..1], ctx)?;
            let pan: f32 = args[1].parse().map_err(|e| anyhow!("pan parse: {e}"))?;
            ctx.app.push_command(Command::SetPan {
                track,
                pan: pan.clamp(-1.0, 1.0),
            });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Send,
        Arc::new(|ctx, args| {
            // Three forms:
            //   :send TRACK SEND_INDEX AMOUNT_DB           (adjust)
            //   :send-add TRACK TARGET AMOUNT_DB [pre|post] (insert)
            //   :send-mode TRACK SEND_INDEX pre|post
            //   :send-enable TRACK SEND_INDEX on|off
            //   :send-remove TRACK SEND_INDEX
            // This single registration handles the "adjust" form.
            if args.len() < 3 {
                bail!("usage: :send TRACK SEND_INDEX AMOUNT_DB");
            }
            let track = parse_track(&args[..1], ctx)?;
            let send_index: usize = args[1]
                .parse()
                .map_err(|e| anyhow!("send index parse: {e}"))?;
            let amount_db: f32 =
                if args[2].eq_ignore_ascii_case("off") || args[2].eq_ignore_ascii_case("-inf") {
                    f32::NEG_INFINITY
                } else {
                    args[2].parse().map_err(|e| anyhow!("dB parse: {e}"))?
                };
            ctx.app.push_command(Command::SetSendAmount {
                track,
                send_index,
                amount_db,
            });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::SendAdd,
        Arc::new(|ctx, args| {
            if args.len() < 3 {
                bail!("usage: :send-add TRACK TARGET AMOUNT_DB [pre|post]");
            }
            let track = parse_track(&args[..1], ctx)?;
            let target = parse_track(&args[1..2], ctx)?;
            let amount_db: f32 = args[2].parse().map_err(|e| anyhow!("dB parse: {e}"))?;
            let mode = if args.len() >= 4 {
                parse_send_mode(&args[3])?
            } else {
                neume_live::SendMode::Post
            };
            ctx.app.push_command(Command::AddSend {
                track,
                target,
                amount_db,
                mode,
            });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::SendRemove,
        Arc::new(|ctx, args| {
            if args.len() < 2 {
                bail!("usage: :send-remove TRACK SEND_INDEX");
            }
            let track = parse_track(&args[..1], ctx)?;
            let send_index: usize = args[1]
                .parse()
                .map_err(|e| anyhow!("send index parse: {e}"))?;
            ctx.app
                .push_command(Command::RemoveSend { track, send_index });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::SendMode,
        Arc::new(|ctx, args| {
            if args.len() < 3 {
                bail!("usage: :send-mode TRACK SEND_INDEX pre|post");
            }
            let track = parse_track(&args[..1], ctx)?;
            let send_index: usize = args[1]
                .parse()
                .map_err(|e| anyhow!("send index parse: {e}"))?;
            let mode = parse_send_mode(&args[2])?;
            ctx.app.push_command(Command::SetSendMode {
                track,
                send_index,
                mode,
            });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::SendEnable,
        Arc::new(|ctx, args| {
            if args.len() < 3 {
                bail!("usage: :send-enable TRACK SEND_INDEX on|off");
            }
            let track = parse_track(&args[..1], ctx)?;
            let send_index: usize = args[1]
                .parse()
                .map_err(|e| anyhow!("send index parse: {e}"))?;
            let enabled = match args[2].to_ascii_lowercase().as_str() {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                other => bail!("expected on|off, got `{other}`"),
            };
            ctx.app.push_command(Command::SetSendEnabled {
                track,
                send_index,
                enabled,
            });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::StopTrack,
        Arc::new(|ctx, args| {
            let track = parse_track(args, ctx)?;
            ctx.app.push_command(Command::StopTrack { track });
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Tap,
        Arc::new(|ctx, _| {
            let now = elapsed_seconds();
            if let Some(bpm) = ctx.app.improv.record_tap(now) {
                ctx.app.snapshot.request_bpm(bpm);
                ctx.app.push_command(Command::SetBpm(bpm));
                ctx.app
                    .snapshot
                    .push_message(format!("tap: {bpm:.2} BPM"), false);
            } else {
                ctx.app.snapshot.push_message("tap recorded", false);
            }
            Ok(())
        }),
    );
    r.register_action(ActionId::SaveSnapshot, Arc::new(save_snapshot));
    r.register_action(ActionId::LoadSnapshot, Arc::new(load_snapshot));
    r.register_action(ActionId::AudioProfile, Arc::new(audio_profile));
    r.register_action(ActionId::SynthProgram, Arc::new(synth_program));
    r.register_action(ActionId::Cue, Arc::new(fire_cue));
    r.register_action(ActionId::Meta, Arc::new(show_metadata));
    r.register_action(ActionId::Cues, Arc::new(show_cues));
    r.register_action(ActionId::Mods, Arc::new(show_modulations));
    r.register_action(ActionId::Automation, Arc::new(show_automations));
    r.register_action(ActionId::Sends, Arc::new(show_sends));
    r.register_action(ActionId::Constraints, Arc::new(show_constraints));
    r.register_action(ActionId::Macros, Arc::new(show_macros));
    r.register_action(ActionId::TheoryOverrides, Arc::new(show_theory_overrides));
    r.register_action(ActionId::Tracks, Arc::new(show_tracks));
    r.register_action(ActionId::Errors, Arc::new(toggle_diagnostic));
    r.register_action(ActionId::Tutorial, Arc::new(start_tutorial_cmd));
    r.register_action(ActionId::Scope, Arc::new(scope_cmd));
    r.register_action(ActionId::Monitor, Arc::new(monitor_cmd));
    r.register_action(
        ActionId::Undo,
        Arc::new(|ctx, _| {
            ctx.app.undo_command();
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Redo,
        Arc::new(|ctx, _| {
            ctx.app.redo_command();
            Ok(())
        }),
    );
    r.register_action(
        ActionId::UndoList,
        Arc::new(|ctx, _| {
            ctx.app.toggle_undo_list();
            Ok(())
        }),
    );
    r.register_action(
        ActionId::UndoBuffer,
        Arc::new(|ctx, _| {
            if ctx.app.undo_buffer().is_none() {
                ctx.app.snapshot.push_message("no buffer history", false);
            }
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Checkpoint,
        Arc::new(|ctx, args| {
            let label = args.first().map_or("manual", String::as_str).to_owned();
            ctx.app.checkpoint_source(label);
            ctx.app
                .snapshot
                .push_message("buffer checkpoint recorded", false);
            Ok(())
        }),
    );
    r.register_action(
        ActionId::History,
        Arc::new(|ctx, _| {
            let lines: Vec<String> = ctx
                .app
                .runtime
                .as_ref()
                .map(neume_live::LiveRuntime::undo_log)
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(i, rec)| {
                    let kind = if rec.is_undoable() { "U" } else { "V" };
                    format!("{i:>3} [{kind}] {}", rec.label())
                })
                .collect();
            if lines.is_empty() {
                ctx.app.snapshot.push_message("history: empty", false);
            } else {
                ctx.app.snapshot.popup = Some(lines.join("\n"));
            }
            Ok(())
        }),
    );
}

/// `:scope <track|master|window|scale|trigger>` controls the waveform scope.
fn scope_cmd(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    let target = args.first().map_or("master", String::as_str);
    ctx.app.show_scope = true;
    match target {
        "window" => {
            ctx.app.scope.cycle_window();
            ctx.app.snapshot.push_message(
                format!("scope window {}", ctx.app.scope.time_window.label()),
                false,
            );
            return Ok(());
        }
        "scale" => {
            ctx.app.scope.toggle_amp_scale();
            ctx.app.snapshot.push_message(
                format!("scope scale {}", ctx.app.scope.amp_scale.label()),
                false,
            );
            return Ok(());
        }
        "trigger" => {
            ctx.app.scope.toggle_trigger();
            ctx.app.snapshot.push_message(
                format!(
                    "scope trigger {}",
                    if ctx.app.scope.trigger.enabled {
                        "on"
                    } else {
                        "off"
                    }
                ),
                false,
            );
            return Ok(());
        }
        _ => {}
    }
    match ctx.app.scope_to_track(target) {
        Ok(()) => {
            ctx.app
                .snapshot
                .push_message(format!("scope -> {target}"), false);
            Ok(())
        }
        Err(err) => {
            ctx.app.snapshot.push_message(format!("scope: {err}"), true);
            Err(anyhow!(err))
        }
    }
}

/// `:monitor [clear|pause|filter <s>]` operates on the MIDI monitor.
fn monitor_cmd(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    ctx.app.show_midi_monitor = true;
    match args.first().map(String::as_str) {
        Some("clear") => {
            ctx.app.midi_monitor.clear();
            ctx.app.snapshot.push_message("monitor: cleared", false);
        }
        Some("pause") => {
            ctx.app.midi_monitor.toggle_pause();
            ctx.app.snapshot.push_message(
                format!(
                    "monitor: {}",
                    if ctx.app.midi_monitor.paused {
                        "paused"
                    } else {
                        "running"
                    }
                ),
                false,
            );
        }
        Some("filter") => {
            let needle = args.get(1).cloned().unwrap_or_default();
            ctx.app.midi_monitor.set_filter(needle.clone());
            ctx.app
                .snapshot
                .push_message(format!("monitor filter: `{needle}`"), false);
        }
        Some(other) => {
            return Err(anyhow!(
                "unknown :monitor sub-command `{other}` (expected clear|pause|filter)"
            ));
        }
        None => {
            ctx.app.snapshot.push_message("monitor: visible", false);
        }
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn toggle_diagnostic(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let has_diag = ctx.app.loaded.as_ref().is_some_and(|loaded| {
        loaded.diagnostic.is_some() || !loaded.constraint_violations.is_empty()
    });
    if !has_diag {
        ctx.app
            .snapshot
            .push_message("no diagnostics to show", false);
        return Ok(());
    }
    ctx.app.show_diagnostic = !ctx.app.show_diagnostic;
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn start_tutorial_cmd(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    ctx.app.start_tutorial();
    Ok(())
}

// The CommandRegistry trait demands `Result<(), anyhow::Error>`.
// These read-only helpers always return `Ok(())`, so the lint is
// suppressed to keep every command handler's signature symmetric.
#[allow(clippy::unnecessary_wraps)]
fn show_metadata(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(sched) = ctx.app.snapshot.schedule.clone() else {
        ctx.app.snapshot.push_message("no schedule loaded", true);
        return Ok(());
    };
    let mut parts: Vec<String> = Vec::new();
    if !sched.title.is_empty() {
        parts.push(format!("title: {}", sched.title));
    }
    if !sched.composer.is_empty() {
        parts.push(format!("composer: {}", sched.composer));
    }
    if !sched.album.is_empty() {
        parts.push(format!("album: {}", sched.album));
    }
    if !sched.key.is_empty() {
        parts.push(format!("key: {}", sched.key));
    }
    if !sched.scale.is_empty() {
        parts.push(format!("scale: {}", sched.scale));
    }
    if !sched.root.is_empty() {
        parts.push(format!("root: {}", sched.root));
    }
    if let Some((n, d)) = sched.meter {
        parts.push(format!("meter: {n}/{d}"));
    }
    if parts.is_empty() {
        ctx.app
            .snapshot
            .push_message("no metadata directives in source", false);
    } else {
        ctx.app.snapshot.push_message(parts.join(" | "), false);
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_cues(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(sched) = ctx.app.snapshot.schedule.clone() else {
        ctx.app.snapshot.push_message("no schedule loaded", true);
        return Ok(());
    };
    if sched.cues.is_empty() && sched.cue_triggers.is_empty() {
        ctx.app.snapshot.push_message("no cues declared", false);
        return Ok(());
    }
    let mut names: Vec<String> = Vec::new();
    for n in sched.cues.keys() {
        let auto = if sched.cue_triggers.contains_key(n) {
            "auto"
        } else {
            "manual"
        };
        names.push(format!("'{n}' ({auto})"));
    }
    for n in sched.cue_triggers.keys() {
        if !sched.cues.contains_key(n) {
            names.push(format!("'{n}' (trigger only)"));
        }
    }
    ctx.app
        .snapshot
        .push_message(format!("cues: {}", names.join(", ")), false);
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_modulations(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(sched) = ctx.app.snapshot.schedule.clone() else {
        ctx.app.snapshot.push_message("no schedule loaded", true);
        return Ok(());
    };
    if sched.modulations.is_empty() {
        ctx.app
            .snapshot
            .push_message("no `mod = lfo` declarations", false);
        return Ok(());
    }
    let descs: Vec<String> = sched
        .modulations
        .iter()
        .map(|(name, plan)| {
            format!(
                "{name}={}@{:.2}Hz d={:.2} cc{} ch{}",
                plan.shape, plan.freq_hz, plan.depth, plan.cc, plan.channel
            )
        })
        .collect();
    ctx.app
        .snapshot
        .push_message(format!("LFOs: {}", descs.join(" | ")), false);
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_automations(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(sched) = ctx.app.snapshot.schedule.clone() else {
        ctx.app.snapshot.push_message("no schedule loaded", true);
        return Ok(());
    };
    if sched.automations.is_empty() {
        ctx.app.snapshot.push_message("no `automate` voices", false);
        return Ok(());
    }
    let descs: Vec<String> = sched
        .automations
        .iter()
        .map(|(name, plan)| {
            format!(
                "{name}: {} {}→{} over {}t (cc{})",
                plan.curve, plan.from, plan.to, plan.span_ticks, plan.cc
            )
        })
        .collect();
    ctx.app
        .snapshot
        .push_message(format!("automations: {}", descs.join(" | ")), false);
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_sends(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(session) = ctx.app.snapshot.session.clone() else {
        ctx.app.snapshot.push_message("no session loaded", true);
        return Ok(());
    };
    let mut lines: Vec<String> = Vec::new();
    for (i, t) in session.tracks.iter().enumerate() {
        if t.sends.is_empty() {
            continue;
        }
        let send_strs: Vec<String> = t
            .sends
            .iter()
            .enumerate()
            .map(|(j, s)| {
                let on = if s.enabled { "on" } else { "off" };
                let mode = match s.mode {
                    neume_live::SendMode::Pre => "pre",
                    neume_live::SendMode::Post => "post",
                };
                let dest = session
                    .tracks
                    .get(s.target)
                    .map_or("?", |t| t.name.as_str());
                let amt = if s.amount_db.is_infinite() {
                    "-inf".to_string()
                } else {
                    format!("{:.1}dB", s.amount_db)
                };
                format!("#{j}->{dest}[{amt}]({mode} {on})")
            })
            .collect();
        lines.push(format!("[{i}] {}: {}", t.name, send_strs.join(", ")));
    }
    if lines.is_empty() {
        ctx.app
            .snapshot
            .push_message("no per-track sends declared", false);
    } else {
        ctx.app
            .snapshot
            .push_message(format!("sends - {}", lines.join("  ;  ")), false);
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_constraints(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(prog) = ctx.app.snapshot.program.clone() else {
        ctx.app.snapshot.push_message("no program loaded", true);
        return Ok(());
    };
    let names: Vec<String> = prog
        .statements
        .iter()
        .filter_map(|s| match s {
            neume_dsl::Stmt::ConstraintDecl { name, params, .. } => {
                Some(format!("{name}({})", params.join(", ")))
            }
            _ => None,
        })
        .collect();
    if names.is_empty() {
        ctx.app
            .snapshot
            .push_message("no constraint declarations", false);
    } else {
        ctx.app
            .snapshot
            .push_message(format!("constraints: {}", names.join(", ")), false);
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_macros(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(prog) = ctx.app.snapshot.program.clone() else {
        ctx.app.snapshot.push_message("no program loaded", true);
        return Ok(());
    };
    let names: Vec<String> = prog
        .statements
        .iter()
        .filter_map(|s| match s {
            neume_dsl::Stmt::MacroDecl { name, params, .. } => Some(format!(
                "{name}({})",
                params
                    .iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            neume_dsl::Stmt::PerformanceMacroDecl { name, states, .. } => {
                Some(if states.is_some() {
                    format!("{name} (stateful performance)")
                } else {
                    format!("{name} (performance)")
                })
            }
            _ => None,
        })
        .collect();
    if names.is_empty() {
        ctx.app
            .snapshot
            .push_message("no macro declarations", false);
    } else {
        ctx.app
            .snapshot
            .push_message(format!("macros: {}", names.join(", ")), false);
    }
    for statement in &prog.statements {
        let neume_dsl::Stmt::PerformanceRouteDecl {
            name,
            source,
            controls,
            ..
        } = statement
        else {
            continue;
        };
        for control in controls {
            let binding = neume_dsl::unparse::unparse_performance_control(control);
            let timing = if control.cv.is_some() && control.downbeat != Some(true) {
                " on downbeat"
            } else {
                ""
            };
            let level = control
                .cv
                .map(|cv| {
                    ctx.app
                        .runtime
                        .as_ref()
                        .and_then(|runtime| runtime.audio_input_level(cv.channel))
                        .and_then(|sample| cv.measure(sample).map(|value| (sample, value)))
                        .map_or_else(
                            || " · awaiting capture".to_owned(),
                            |(sample, value)| format!(" · input {sample:+.5}, gesture {value}"),
                        )
                })
                .unwrap_or_default();
            ctx.app
                .snapshot
                .push_message(format!("{name} [{source}] {binding}{timing}{level}"), false);
        }
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_theory_overrides(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(sched) = ctx.app.snapshot.schedule.clone() else {
        ctx.app.snapshot.push_message("no schedule loaded", true);
        return Ok(());
    };
    let descs: Vec<String> = sched
        .sections
        .iter()
        .filter_map(|p| {
            p.theory_override
                .as_ref()
                .map(|(axis, recipe)| format!("'{}': {axis} -> {recipe}", p.name))
        })
        .collect();
    if descs.is_empty() {
        ctx.app
            .snapshot
            .push_message("no section theory overrides", false);
    } else {
        ctx.app
            .snapshot
            .push_message(format!("theory overrides: {}", descs.join(" | ")), false);
    }
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn show_tracks(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    _args: &[String],
) -> Result<(), anyhow::Error> {
    let Some(session) = ctx.app.snapshot.session.clone() else {
        ctx.app.snapshot.push_message("no session loaded", true);
        return Ok(());
    };
    let descs: Vec<String> = session
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let kind = match t.kind {
                neume_live::TrackKind::Midi => "midi",
                neume_live::TrackKind::Audio => "audio",
                neume_live::TrackKind::Send => "send",
                neume_live::TrackKind::Master => "master",
            };
            let flags = format!(
                "{}{}{}",
                if t.mute { "M" } else { "-" },
                if t.solo { "S" } else { "-" },
                if t.armed { "R" } else { "-" }
            );
            format!(
                "[{i}] {} ({}) v={:.1}dB p={:.2} {} sends={}",
                t.name,
                kind,
                t.volume_db,
                t.pan,
                flags,
                t.sends.len()
            )
        })
        .collect();
    if descs.is_empty() {
        ctx.app.snapshot.push_message("no tracks", false);
    } else {
        ctx.app
            .snapshot
            .push_message(format!("tracks - {}", descs.join("  ;  ")), false);
    }
    Ok(())
}

fn fire_cue(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    let name = args
        .first()
        .ok_or_else(|| anyhow!("usage: :cue NAME"))?
        .clone();
    let Some(runtime) = ctx.app.runtime.as_ref() else {
        bail!("runtime not started");
    };
    runtime.fire_cue(name.clone());
    ctx.app
        .snapshot
        .push_message(format!("cue fired: {name}"), false);
    Ok(())
}

#[allow(clippy::unnecessary_wraps)]
fn audio_profile(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    if args.first().is_some_and(|argument| argument == "list") {
        let catalog = neume_rt::enumerate_audio_devices();
        ctx.app.snapshot.popup = Some(serde_json::to_string_pretty(&catalog)?);
        ctx.app.snapshot.push_message(
            format!("audio catalog ({} devices)", catalog.devices.len()),
            false,
        );
        return Ok(());
    }

    if args.first().is_some_and(|argument| argument == "reopen") {
        if args.len() != 1 {
            bail!("usage: :audio-profile reopen");
        }
        let profile = ctx.app.load_audio_profile().map_err(anyhow::Error::msg)?;
        let overrides = ctx.app.audio_overrides.clone();
        let runtime = ctx
            .app
            .runtime
            .as_mut()
            .ok_or_else(|| anyhow!("runtime not started"))?;
        runtime
            .reopen_audio(&profile, &overrides)
            .map_err(|error| anyhow!("audio reopen failed: {error}"))?;
        let output = &runtime.audio_report().negotiated.output;
        ctx.app.snapshot.push_message(
            format!(
                "audio reopened: {}:{} at {} Hz, {} channels",
                output.device.backend,
                output.device.backend_device_id,
                output.sample_rate_hz,
                output.channels
            ),
            false,
        );
        return Ok(());
    }

    if args.is_empty() || args.first().is_some_and(|argument| argument == "status") {
        let mut lines = vec![format!(
            "profile: {}",
            ctx.app
                .audio_profile_path
                .as_ref()
                .map_or_else(|| "<none>".to_owned(), |path| path.display().to_string())
        )];
        if let Some(runtime) = ctx.app.runtime.as_ref() {
            let report = runtime.audio_report();
            let output = &report.negotiated.output;
            lines.push(format!(
                "output: {}:{} at {} Hz, {} channels, {:?}, buffer {:?}",
                output.device.backend,
                output.device.backend_device_id,
                output.sample_rate_hz,
                output.channels,
                output.sample_format,
                output.buffer_frames
            ));
            if let Some(input) = &report.negotiated.input {
                lines.push(format!(
                    "input: {}:{} at {} Hz, {} channels, {:?}, buffer {:?}",
                    input.device.backend,
                    input.device.backend_device_id,
                    input.sample_rate_hz,
                    input.channels,
                    input.sample_format,
                    input.buffer_frames
                ));
            } else {
                lines.push("input: disabled".to_owned());
            }
            lines.push(format!("fallbacks: {}", report.fallbacks.len()));
        }
        ctx.app.snapshot.popup = Some(lines.join("\n"));
        ctx.app.snapshot.push_message("audio profile status", false);
        return Ok(());
    }

    if args.len() != 1 {
        bail!("usage: :audio-profile [status|list|reopen|PATH]");
    }
    let path = std::path::PathBuf::from(&args[0]);
    let source = std::fs::read_to_string(&path)?;
    neume_rt::AudioProfile::from_toml(&source)
        .map_err(|error| anyhow!("audio profile `{}`: {error}", path.display()))?;
    ctx.app.set_audio_profile_path(path.clone());
    ctx.app.start_runtime();
    ctx.app
        .snapshot
        .push_message(format!("audio profile: {}", path.display()), false);
    Ok(())
}

fn synth_program(
    ctx: &mut crate::commands::registry::CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    if args.len() < 2 {
        bail!("usage: :synth-program TRACK PRESET");
    }
    let track = parse_track(&args[..1], ctx)?;
    let preset = args[1].clone();
    let Some(session) = ctx.app.snapshot.session.as_ref() else {
        bail!("no session loaded");
    };
    let Some(t) = session.tracks.get(track) else {
        bail!("track {track} out of range");
    };
    let channel = t.midi_channel;
    let Some(runtime) = ctx.app.runtime.as_ref() else {
        bail!("runtime not started");
    };
    runtime.set_synth_program(channel, &preset);
    ctx.app
        .snapshot
        .push_message(format!("synth program: track {track} -> '{preset}'"), false);
    Ok(())
}

fn parse_send_mode(raw: &str) -> Result<neume_live::SendMode, anyhow::Error> {
    match raw.to_ascii_lowercase().as_str() {
        "pre" => Ok(neume_live::SendMode::Pre),
        "post" => Ok(neume_live::SendMode::Post),
        other => bail!("expected pre|post, got `{other}`"),
    }
}

pub(crate) fn parse_quantize(raw: &str) -> Result<LaunchQuantize, anyhow::Error> {
    Ok(match raw {
        "none" => LaunchQuantize::None,
        "1/16" => LaunchQuantize::Sixteenth,
        "1/4" => LaunchQuantize::Beat,
        "1/2" => LaunchQuantize::HalfBar,
        "1" => LaunchQuantize::Bar,
        other => bail!("unknown quantize `{other}`"),
    })
}

fn launch(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let scene_name = args
        .first()
        .ok_or_else(|| anyhow!("usage: :launch SCENE [TRACK]"))?;
    let session = ctx
        .app
        .snapshot
        .session
        .as_ref()
        .ok_or_else(|| anyhow!("no session loaded"))?;
    let scene = resolve_scene(session, scene_name)?;
    if let Some(track_tok) = args.get(1) {
        let track = resolve_track(session, track_tok)?;
        ctx.app.push_command(Command::LaunchClip { track, scene });
    } else {
        ctx.app.push_command(Command::LaunchScene { scene });
    }
    Ok(())
}

fn rec(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let sub = args
        .first()
        .ok_or_else(|| anyhow!("usage: :rec arm|disarm TRACK"))?;
    let track = parse_track(&args[1..], ctx)?;
    match sub.as_str() {
        "arm" | "disarm" => {
            let desired = sub == "arm";
            let current = ctx
                .app
                .snapshot
                .track_states
                .get(track)
                .is_some_and(|state| state.armed);
            if current != desired {
                ctx.app.push_command(Command::ToggleArm { track });
                if let Some(state) = ctx.app.snapshot.track_states.get_mut(track) {
                    state.armed = desired;
                }
            }
            Ok(())
        }
        other => bail!("unknown rec subcommand `{other}`"),
    }
}

fn parse_track(args: &[String], ctx: &CommandContext<'_>) -> Result<usize, anyhow::Error> {
    let tok = args.first().ok_or_else(|| anyhow!("expected TRACK"))?;
    let session = ctx
        .app
        .snapshot
        .session
        .as_ref()
        .ok_or_else(|| anyhow!("no session loaded"))?;
    resolve_track(session, tok)
}

fn resolve_track(session: &neume_live::Session, token: &str) -> Result<usize, anyhow::Error> {
    if let Ok(i) = token.parse::<usize>() {
        return Ok(i);
    }
    session
        .tracks
        .iter()
        .position(|t| t.name == token)
        .ok_or_else(|| anyhow!("unknown track `{token}`"))
}

fn resolve_scene(session: &neume_live::Session, token: &str) -> Result<usize, anyhow::Error> {
    if let Ok(i) = token.parse::<usize>() {
        return Ok(i);
    }
    session
        .scenes
        .iter()
        .position(|s| s.name == token)
        .ok_or_else(|| anyhow!("unknown scene `{token}`"))
}

fn elapsed_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn save_snapshot(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let path = args
        .first()
        .ok_or_else(|| anyhow!("usage: :save-snapshot PATH"))?;
    let snap = crate::commands::improv::SnapshotFile {
        bpm: ctx.app.snapshot.effective_bpm(),
        beats_per_bar: ctx.app.snapshot.transport.beats_per_bar,
        beat_unit: ctx.app.snapshot.transport.beat_unit,
        quantize: ctx.app.improv.quantize,
    };
    let toml = toml::to_string_pretty(&snap).map_err(|e| anyhow!("toml serialize: {e}"))?;
    std::fs::write(path, toml)?;
    ctx.app
        .snapshot
        .push_message(format!("saved snapshot -> {path}"), false);
    Ok(())
}

fn load_snapshot(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let path = args
        .first()
        .ok_or_else(|| anyhow!("usage: :load-snapshot PATH"))?;
    let raw = std::fs::read_to_string(path)?;
    let snap: SnapshotFile = toml::from_str(&raw).map_err(|e| anyhow!("toml parse: {e}"))?;
    ctx.app.snapshot.request_bpm(snap.bpm);
    ctx.app.snapshot.transport.beats_per_bar = snap.beats_per_bar;
    ctx.app.snapshot.transport.beat_unit = snap.beat_unit;
    ctx.app.improv.quantize = snap.quantize;
    ctx.app.push_command(Command::SetBpm(snap.bpm));
    ctx.app
        .push_command(Command::SetMeter(snap.beats_per_bar, snap.beat_unit));
    ctx.app
        .push_command(Command::SetLaunchQuantize(snap.quantize));
    ctx.app
        .snapshot
        .push_message(format!("loaded snapshot {path}"), false);
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SnapshotFile {
    bpm: f64,
    beats_per_bar: u32,
    beat_unit: u32,
    quantize: LaunchQuantize,
}
