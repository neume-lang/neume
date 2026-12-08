//! Composition-mode commands: parse, save, export, schedule.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail};
use neume_core::{MidiEvent, Pattern};
use neume_dsl::Schedule;
use neume_foreign::pattern_to_lilypond;
use neume_output::{
    ControlEvent, ControlPattern, MidiMetadata, MusicXmlOptions, RppOptions, write_midi,
    write_multi_voice_midi, write_multi_voice_musicxml, write_rpp,
};

use neume_app::actions::ActionId;

use crate::commands::improv::parse_quantize;
use crate::commands::registry::{CommandContext, CommandRegistry};

/// Install every composition command into `r`.
pub fn install(r: &mut CommandRegistry) {
    r.register_action(
        ActionId::Parse,
        Arc::new(|ctx, _args| {
            ctx.app.reparse()?;
            Ok(())
        }),
    );
    r.register_action(ActionId::Autoreparse, Arc::new(configure_autoreparse));
    r.register_action(ActionId::Watch, Arc::new(configure_watch));
    r.register_action(ActionId::SwapPolicy, Arc::new(configure_swap_policy));
    r.register_action(
        ActionId::Save,
        Arc::new(|ctx, args| {
            let path = args.first().map(PathBuf::from);
            ctx.app.save(path.as_deref())?;
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Open,
        Arc::new(|ctx, args| {
            let path = args.first().ok_or_else(|| anyhow!("usage: :open <path>"))?;
            if ctx.app.modified() {
                ctx.app
                    .snapshot
                    .push_message("unsaved changes; :open! to discard, :w to save", true);
                return Ok(());
            }
            ctx.app.open(path)?;
            Ok(())
        }),
    );
    r.register_action(
        ActionId::OpenForce,
        Arc::new(|ctx, args| {
            let path = args
                .first()
                .ok_or_else(|| anyhow!("usage: :open! <path>"))?;
            ctx.app.open(path)?;
            Ok(())
        }),
    );
    r.register_action(ActionId::Export, Arc::new(export));
    r.register_action(ActionId::Schedule, Arc::new(schedule_print));
    r.register_action(ActionId::Denote, Arc::new(denote_dump));
    r.register_action(ActionId::Theory, Arc::new(theory_print));
    r.register_action(ActionId::Eval, Arc::new(eval_expr));
    r.register_action(ActionId::Goto, Arc::new(goto));
    r.register_action(
        ActionId::Help,
        Arc::new(|ctx, _args| {
            ctx.app.show_help = !ctx.app.show_help;
            Ok(())
        }),
    );
    // `:language` (alias `:lang`, `:view`) opens the Ctrl-Shift-L
    // language-view picker. This is the keyboard-free fallback for
    // terminals (Terminal.app, VSCode terminal) that intercept the
    // chord at the OS level.
    r.register_action(
        ActionId::Language,
        Arc::new(|ctx, _args| {
            ctx.app.toggle_language_view_menu();
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Quit,
        Arc::new(|ctx, _args| {
            if ctx.app.modified() {
                ctx.app
                    .snapshot
                    .push_message("unsaved changes; :quit! to discard, :w to save", true);
                return Ok(());
            }
            ctx.app.should_quit = true;
            Ok(())
        }),
    );
    r.register_action(
        ActionId::QuitForce,
        Arc::new(|ctx, _args| {
            ctx.app.should_quit = true;
            Ok(())
        }),
    );
    r.register_action(
        ActionId::Run,
        Arc::new(|ctx, _args| {
            ctx.app.toggle_mode();
            Ok(())
        }),
    );
    r.register_action(
        ActionId::SaveProject,
        Arc::new(|ctx, args| {
            let path = args.first().map(PathBuf::from);
            ctx.app.save_project(path.as_deref())?;
            Ok(())
        }),
    );
    r.register_action(
        ActionId::LoadProject,
        Arc::new(|ctx, args| {
            let path = args
                .first()
                .ok_or_else(|| anyhow!("usage: :load-project <path>"))?;
            ctx.app.load_project(&PathBuf::from(path))?;
            Ok(())
        }),
    );
    r.register_action(ActionId::Click, Arc::new(click_command));
    r.register_action(ActionId::CountIn, Arc::new(count_in_command));
    r.register_action(ActionId::Panic, Arc::new(panic_command));
}

fn configure_autoreparse(
    ctx: &mut CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    match args {
        [] => {
            let status = ctx.app.auto_reparse_delay.map_or_else(
                || "off".to_owned(),
                |delay| format!("on ({} ms)", delay.as_millis()),
            );
            ctx.app.snapshot.push_message(
                format!(
                    "autoreparse {status}; usage: :autoreparse on [milliseconds]|off (default off, default delay {} ms)",
                    crate::app::DEFAULT_SOURCE_REPARSE_DEBOUNCE.as_millis()
                ),
                false,
            );
        }
        [mode] if mode == "off" => ctx.app.set_auto_reparse_delay(None),
        [mode] if mode == "on" => ctx
            .app
            .set_auto_reparse_delay(Some(crate::app::DEFAULT_SOURCE_REPARSE_DEBOUNCE)),
        [mode, milliseconds] if mode == "on" => {
            let milliseconds = milliseconds
                .parse::<u64>()
                .map_err(|error| anyhow!("invalid debounce milliseconds: {error}"))?;
            if milliseconds == 0 {
                bail!("debounce milliseconds must be greater than zero");
            }
            ctx.app
                .set_auto_reparse_delay(Some(Duration::from_millis(milliseconds)));
        }
        _ => bail!("usage: :autoreparse on [milliseconds]|off"),
    }
    Ok(())
}

fn configure_watch(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    match args {
        [] => ctx.app.snapshot.push_message(
            format!(
                "source watch {}; usage: :watch on|off (default off)",
                if ctx.app.watch_source_file {
                    "on"
                } else {
                    "off"
                }
            ),
            false,
        ),
        [mode] if mode == "on" => ctx.app.set_source_watch_enabled(true)?,
        [mode] if mode == "off" => ctx.app.set_source_watch_enabled(false)?,
        _ => bail!("usage: :watch on|off"),
    }
    Ok(())
}

fn configure_swap_policy(
    ctx: &mut CommandContext<'_>,
    args: &[String],
) -> Result<(), anyhow::Error> {
    match args {
        [] => ctx.app.snapshot.push_message(
            format!(
                "swap policy {}; usage: :swap-policy session|cut|boundary QUANTIZE|crossfade TICKS",
                ctx.app.live_swap_policy_description()
            ),
            false,
        ),
        [mode] if mode == "session" => {
            ctx.app.set_live_swap_policy(None);
        }
        [mode] if mode == "cut" => {
            ctx.app
                .set_live_swap_policy(Some(neume_live::SwapPolicy::Cut));
        }
        [mode, quantize] if mode == "boundary" => {
            ctx.app
                .set_live_swap_policy(Some(neume_live::SwapPolicy::Boundary(parse_quantize(
                    quantize,
                )?)));
        }
        [mode, ticks] if mode == "crossfade" => {
            let over = ticks
                .strip_suffix("ticks")
                .unwrap_or(ticks)
                .parse::<neume_core::ticks::Ticks>()
                .map_err(|error| anyhow!("invalid crossfade ticks: {error}"))?;
            if over <= 0 {
                bail!("crossfade ticks must be greater than zero");
            }
            ctx.app
                .set_live_swap_policy(Some(neume_live::SwapPolicy::Crossfade { over }));
        }
        _ => bail!("usage: :swap-policy session|cut|boundary QUANTIZE|crossfade TICKS"),
    }
    Ok(())
}

fn click_command(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let sub = args
        .first()
        .ok_or_else(|| anyhow!("usage: :click on|off|vol DB|freq HZ|accent HZ|accent-on BEAT"))?;
    match sub.as_str() {
        "on" => {
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickEnabled(true));
            ctx.app.snapshot.click_enabled = true;
        }
        "off" => {
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickEnabled(false));
            ctx.app.snapshot.click_enabled = false;
        }
        "vol" | "volume" => {
            let raw = args
                .get(1)
                .ok_or_else(|| anyhow!("usage: :click vol <db>"))?;
            let db: f32 = raw
                .parse()
                .map_err(|_| anyhow!("invalid dB value `{raw}`"))?;
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickVolume(db));
        }
        "freq" | "frequency" => {
            let raw = args
                .get(1)
                .ok_or_else(|| anyhow!("usage: :click freq <hz>"))?;
            let hz: f32 = raw
                .parse()
                .map_err(|_| anyhow!("invalid frequency `{raw}`"))?;
            // Match accent to a reasonable default (regular * 1.5) so a
            // single-arg invocation gives both a regular and an
            // audibly-distinct accent click.
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickFrequency {
                    regular: hz,
                    accent: hz * 1.5,
                });
        }
        "accent" => {
            let raw = args
                .get(1)
                .ok_or_else(|| anyhow!("usage: :click accent <hz>"))?;
            let hz: f32 = raw
                .parse()
                .map_err(|_| anyhow!("invalid frequency `{raw}`"))?;
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickFrequency {
                    regular: hz / 1.5,
                    accent: hz,
                });
        }
        "accent-on" => {
            let raw = args
                .get(1)
                .ok_or_else(|| anyhow!("usage: :click accent-on <beat>"))?;
            let beat: u32 = raw.parse().map_err(|_| anyhow!("invalid beat `{raw}`"))?;
            ctx.app
                .push_command(crate::bridge::live::Command::SetClickAccentOn(beat));
        }
        other => bail!("unknown :click subcommand `{other}`"),
    }
    Ok(())
}

fn count_in_command(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let raw = args
        .first()
        .ok_or_else(|| anyhow!("usage: :count-in <bars>"))?;
    let bars: u32 = raw
        .parse()
        .map_err(|_| anyhow!("invalid bar count `{raw}`"))?;
    ctx.app
        .push_command(crate::bridge::live::Command::ArmCountIn(bars));
    ctx.app.snapshot.count_in_bars = bars;
    ctx.app
        .snapshot
        .push_message(format!("count-in {bars} bar(s)"), false);
    Ok(())
}

// Command callbacks share one fallible signature so the registry can dispatch
// them uniformly, even when a particular callback cannot fail locally.
#[allow(clippy::unnecessary_wraps)]
fn panic_command(ctx: &mut CommandContext<'_>, _args: &[String]) -> Result<(), anyhow::Error> {
    ctx.app
        .push_command(crate::bridge::live::Command::MidiPanic);
    ctx.app.snapshot.push_message("midi panic", false);
    Ok(())
}

fn schedule_or_err<'a>(ctx: &'a CommandContext<'_>) -> Result<&'a Schedule, anyhow::Error> {
    ctx.app
        .snapshot
        .schedule
        .as_deref()
        .ok_or_else(|| anyhow!("no schedule available; run :parse"))
}

fn pick_pattern<'a>(
    sched: &'a Schedule,
    voice: Option<&str>,
) -> Result<(&'a str, &'a Pattern<MidiEvent>), anyhow::Error> {
    match voice {
        Some(name) => sched
            .voices
            .iter()
            .find(|(k, _)| k.as_str() == name)
            .map(|(k, v)| (k.as_str(), v))
            .ok_or_else(|| anyhow!("voice `{name}` not in schedule")),
        None => sched
            .voices
            .iter()
            .next()
            .map(|(k, v)| (k.as_str(), v))
            .ok_or_else(|| anyhow!("schedule has no voices")),
    }
}

/// Build the CC control streams merged into an exported voice's MIDI
/// track: the voice's own `automate` plan (if any) plus every global
/// `mod name = lfo ...` modulation, sampled across `span_ticks`. The
/// automation stream fires on the voice's resolved channel (read off its
/// note events, defaulting to channel 0 for a pure-`automate` voice whose
/// note pattern is empty); each modulation stream fires on its own
/// configured channel. Modulation values come from
/// [`neume_dsl::ModulationPlan::sample_cc`], the sampler the live runtime
/// uses, so a `:export midi` file and a live take agree.
fn build_controls(
    sched: &Schedule,
    voice_name: &str,
    pattern: &Pattern<MidiEvent>,
    bpm: f64,
    ppq: u32,
    span_ticks: neume_core::ticks::Ticks,
) -> Vec<ControlPattern> {
    let mut controls: Vec<ControlPattern> = Vec::new();

    if let Some(plan) = sched.automations.get(voice_name) {
        let channel = pattern.events().first().map_or(0, MidiEvent::channel);
        let events = plan
            .points
            .iter()
            .map(|(tick, value)| ControlEvent {
                start_tick: *tick,
                cc_number: plan.cc,
                value: *value,
                channel,
            })
            .collect();
        controls.push(ControlPattern::new(
            format!("{voice_name} automation"),
            events,
        ));
    }

    if span_ticks > 0 && !sched.modulations.is_empty() {
        let step = neume_core::ticks::Ticks::from((ppq / 24).max(1));
        let seconds_per_tick = 60.0 / (bpm * f64::from(ppq.max(1)));
        for (name, plan) in &sched.modulations {
            let mut events: Vec<ControlEvent> = Vec::new();
            let mut t: neume_core::ticks::Ticks = 0;
            while t < span_ticks {
                events.push(ControlEvent {
                    start_tick: t,
                    cc_number: plan.cc,
                    value: plan.sample_cc(t as f64 * seconds_per_tick),
                    channel: plan.channel,
                });
                t += step;
            }
            controls.push(ControlPattern::new(format!("mod {name}"), events));
        }
    }

    controls
}

fn parse_kwargs(args: &[String]) -> KwArgs {
    let mut kw = KwArgs::default();
    let mut i = 0;
    while i < args.len() {
        let tok = &args[i];
        if let Some(rest) = tok.strip_prefix("--") {
            // `--key value` or `--key=value`.
            let (key, value) = if let Some((k, v)) = rest.split_once('=') {
                (k.to_owned(), v.to_owned())
            } else if i + 1 < args.len() {
                let value = args[i + 1].clone();
                i += 1;
                (rest.to_owned(), value)
            } else {
                (rest.to_owned(), String::new())
            };
            match key.as_str() {
                "voice" => kw.voice = Some(value),
                "bpm" => kw.bpm = value.parse().ok(),
                "ppq" => kw.ppq = value.parse().ok(),
                "title" => kw.title = Some(value),
                _ => {}
            }
        }
        i += 1;
    }
    kw
}

#[derive(Default)]
struct KwArgs {
    voice: Option<String>,
    bpm: Option<f64>,
    ppq: Option<u32>,
    title: Option<String>,
}

fn export(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    if args.len() < 2 {
        bail!(
            "usage: :export <midi|lilypond|musicxml|rpp> <path> [--voice NAME] [--bpm N] [--ppq N]"
        );
    }
    let fmt = args[0].as_str();
    if !matches!(fmt, "midi" | "lilypond" | "musicxml" | "rpp") {
        bail!("unknown export format `{fmt}`");
    }
    let path = PathBuf::from(&args[1]);
    let kw = parse_kwargs(&args[2..]);
    let sched = schedule_or_err(ctx)?;
    let bpm = kw.bpm.unwrap_or(sched.bpm);
    let ppq = kw.ppq.unwrap_or(sched.ppq);
    let title = kw.title.unwrap_or_else(|| ctx.app.label_for_status());
    let hooks = ctx
        .app
        .snapshot
        .program
        .as_deref()
        .map(|program| {
            let source = ctx
                .app
                .snapshot
                .loaded
                .as_ref()
                .map_or("", |loaded| loaded.source.as_str());
            crate::app::App::stage_hooks(
                program,
                source,
                &ctx.app.label_for_status(),
                &[neume_dsl::lifecycle::HookPhase::Export],
            )
        })
        .transpose()?;
    match fmt {
        "midi" => {
            if let Some(v) = kw.voice.as_deref() {
                let (name, pat) = pick_pattern(sched, Some(v))?;
                let controls = build_controls(sched, name, pat, bpm, ppq, pat.duration_ticks());
                write_midi(pat, &path, bpm, ppq, name, &controls, None)?;
            } else {
                let voices: Vec<(&str, &Pattern<MidiEvent>)> =
                    sched.voices.iter().map(|(k, v)| (k.as_str(), v)).collect();
                let controls_owned: Vec<Vec<ControlPattern>> = voices
                    .iter()
                    .map(|(name, pat)| {
                        build_controls(sched, name, pat, bpm, ppq, pat.duration_ticks())
                    })
                    .collect();
                let controls_per_voice: Vec<&[ControlPattern]> =
                    controls_owned.iter().map(Vec::as_slice).collect();
                let meta = MidiMetadata {
                    title: title.as_str(),
                    composer: "",
                    album: "",
                    meter: neume_dsl::schedule_meter(sched.meter),
                    cycle: Some(&sched.cycle),
                    tempo: &[],
                };
                write_multi_voice_midi(&voices, &path, bpm, ppq, &controls_per_voice, &meta, None)?;
            }
        }
        "lilypond" => {
            // Grammar-driven AST emission via panproto-parse.
            // bpm / ppq / staff_name / title metadata are not currently
            // surfaced by the AST emitter; structural pitch + duration
            // emission is sufficient for the score-level round trip.
            let (_name, pat) = pick_pattern(sched, kw.voice.as_deref())?;
            let bytes = pattern_to_lilypond(pat).map_err(|e| anyhow::anyhow!("{e}"))?;
            std::fs::write(&path, bytes)?;
        }
        "musicxml" => {
            let voices: Vec<(&str, &Pattern<MidiEvent>)> = match kw.voice.as_deref() {
                Some(v) => {
                    let (n, p) = pick_pattern(sched, Some(v))?;
                    vec![(n, p)]
                }
                None => sched.voices.iter().map(|(k, v)| (k.as_str(), v)).collect(),
            };
            let meter = neume_dsl::schedule_meter(sched.meter);
            let opts = MusicXmlOptions {
                part_name: title.as_str(),
                part_id: "P1",
                divisions: ppq,
                ppq,
                bar_ticks: neume_dsl::meter_bar_ticks(meter, ppq),
                meter,
                work_title: title.as_str(),
            };
            write_multi_voice_musicxml(&voices, &path, &opts)?;
        }
        "rpp" => {
            let voices: Vec<(&str, &Pattern<MidiEvent>)> = match kw.voice.as_deref() {
                Some(v) => {
                    let (n, p) = pick_pattern(sched, Some(v))?;
                    vec![(n, p)]
                }
                None => sched.voices.iter().map(|(k, v)| (k.as_str(), v)).collect(),
            };
            let opts = RppOptions {
                bpm,
                ppq,
                bar_ticks: neume_core::ticks::BAR,
                project_title: title.as_str(),
            };
            write_rpp(&voices, &path, &opts)?;
        }
        _ => unreachable!("export format checked before staging hooks"),
    }
    ctx.app
        .snapshot
        .push_message(format!("exported {fmt} -> {}", path.display()), false);
    if let Some(hooks) = hooks {
        ctx.app.emit_hooks(hooks);
    }
    Ok(())
}

fn schedule_print(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let sched = schedule_or_err(ctx)?;
    let kw = parse_kwargs(args);
    let summary = if let Some(name) = kw.voice {
        let (_, pat) = pick_pattern(sched, Some(&name))?;
        format!("voice {name}: {} events", pat.events().len())
    } else {
        format!(
            "{} voices, {} sections",
            sched.voices.len(),
            sched.sections.len()
        )
    };
    ctx.app.snapshot.push_message(summary, false);
    Ok(())
}

fn denote_dump(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let prog = ctx
        .app
        .snapshot
        .program
        .as_deref()
        .ok_or_else(|| anyhow!("no program loaded"))?;
    let schema = neume_dsl::denote::denote(prog)?;
    let json =
        serde_json::to_string_pretty(&schema).map_err(|e| anyhow!("denote JSON error: {e}"))?;
    let mut out_path: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(tok) = iter.next() {
        if tok == "--out"
            && let Some(next) = iter.next()
        {
            out_path = Some(PathBuf::from(next));
        }
    }
    if let Some(p) = out_path {
        std::fs::write(&p, &json)?;
        ctx.app
            .snapshot
            .push_message(format!("wrote denote schema -> {}", p.display()), false);
    } else {
        ctx.app.snapshot.push_message(
            format!("denote schema: {} vertices", schema.vertex_count()),
            false,
        );
    }
    Ok(())
}

fn theory_print(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let prog = ctx
        .app
        .snapshot
        .program
        .as_deref()
        .ok_or_else(|| anyhow!("no program loaded"))?;
    let axis = args.first().cloned().unwrap_or_else(|| "pitch".to_owned());
    let theory = neume_dsl::theory::theory(prog, &axis);
    ctx.app.snapshot.push_message(
        format!(
            "theory `{axis}`: {} sorts, {} ops, {} eqs",
            theory.sorts.len(),
            theory.ops.len(),
            theory.eqs.len()
        ),
        false,
    );
    Ok(())
}

fn eval_expr(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    if args.is_empty() {
        bail!("usage: :eval <expression>");
    }
    let source = args.join(" ");
    if let Some((voice, constraint_id)) = parse_solver_retract(&source)? {
        ctx.app
            .push_command(crate::bridge::live::Command::RetractSolverConstraint {
                voice,
                constraint_id,
            });
        ctx.app
            .snapshot
            .push_message("queued solver retraction", false);
        return Ok(());
    }
    if source.trim_start().starts_with("steer ") {
        let mut program = ctx.app.eval_session.program().clone();
        let handler = neume_dsl::parse(&format!("on cue '__eval_solver__' : {source}\n"))?;
        program.statements.extend(handler.statements);
        let schedule = neume_standard::schedule(&program)?;
        let body = schedule
            .cues
            .get("__eval_solver__")
            .ok_or_else(|| anyhow!("solver steer produced no command"))?;
        let mut commands = Vec::new();
        collect_solver_commands(body, &mut commands);
        if commands.is_empty() {
            bail!(":eval steer requires post(max_pitch(N)) or retract(ID)");
        }
        let count = commands.len();
        for command in commands {
            ctx.app
                .push_command(crate::bridge::live::Command::SteerSolver { command });
        }
        ctx.app
            .snapshot
            .push_message(format!("queued {count} solver edit(s)"), false);
        return Ok(());
    }
    let outcome = ctx.app.eval_session.eval_line(&source)?;
    if outcome.changes_program() {
        ctx.app.commit_eval_history()?;
    }
    let rendered = outcome.to_string();
    if let Some(music) = ctx
        .app
        .eval_session
        .lower_music(outcome.value(), "__eval__")?
    {
        let events = music.pattern.len();
        ctx.app.schedule_eval_music(music);
        ctx.app
            .snapshot
            .push_message(format!("scheduled {events} events: {rendered}"), false);
    } else {
        ctx.app.snapshot.push_message(rendered, false);
    }
    Ok(())
}

fn collect_solver_commands(
    body: &neume_dsl::schedule::CueBody,
    output: &mut Vec<neume_dsl::schedule::SolverCueCommand>,
) {
    match body {
        neume_dsl::schedule::CueBody::Pattern(_) => {}
        neume_dsl::schedule::CueBody::Solver(command) => {
            output.push(command.clone());
        }
        neume_dsl::schedule::CueBody::Composite(bodies) => {
            for body in bodies {
                collect_solver_commands(body, output);
            }
        }
    }
}

fn parse_solver_retract(source: &str) -> Result<Option<(String, u64)>, anyhow::Error> {
    let Some(rest) = source.trim().strip_prefix("steer ") else {
        return Ok(None);
    };
    let Some((voice, action)) = rest.trim().split_once(char::is_whitespace) else {
        return Ok(None);
    };
    let action = action.trim();
    if !action.starts_with("retract") {
        return Ok(None);
    }
    let id = action
        .strip_prefix("retract(")
        .and_then(|value| value.strip_suffix(')'))
        .ok_or_else(|| anyhow!("usage: :eval steer VOICE retract(ID)"))?
        .parse::<u64>()
        .map_err(|_| anyhow!("constraint id must be a non-negative integer"))?;
    Ok(Some((voice.to_owned(), id)))
}

fn goto(ctx: &mut CommandContext<'_>, args: &[String]) -> Result<(), anyhow::Error> {
    let target = args
        .first()
        .ok_or_else(|| anyhow!("usage: :goto BAR | VOICE"))?;
    if let Ok(bar) = target.parse::<u32>() {
        ctx.app.composition.current_bar = bar;
        ctx.app
            .snapshot
            .push_message(format!("goto bar {bar}"), false);
    } else {
        bail!("goto by voice name is not supported; pass a bar number");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;
    use crate::bridge::live::{Command, channel};

    #[test]
    fn eval_steer_post_routes_a_typed_solver_command() {
        let (tx, rx) = channel();
        let mut app = App::with_command_tx(tx);
        app.load_buffer(
            "live",
            concat!(
                "voice alto on strings = solve { ",
                "slots 1 of '?'; where []; plan lex; seed 7 ",
                "} live horizon 1 bar\n",
            ),
        )
        .unwrap();
        let mut context = CommandContext { app: &mut app };

        eval_expr(&mut context, &["steer alto post(max_pitch(64))".to_owned()]).unwrap();

        let command = rx.try_recv().expect("solver edit command queued");
        assert!(matches!(
            command,
            Command::SteerSolver { command } if command.voice() == "alto"
        ));
    }

    #[test]
    fn eval_steer_retract_routes_the_stable_constraint_id() {
        let (tx, rx) = channel();
        let mut app = App::with_command_tx(tx);
        let mut context = CommandContext { app: &mut app };

        eval_expr(&mut context, &["steer alto retract(42)".to_owned()]).unwrap();

        assert!(matches!(
            rx.try_recv().expect("solver retract command queued"),
            Command::RetractSolverConstraint {
                ref voice,
                constraint_id: 42,
            } if voice == "alto"
        ));
    }
}
