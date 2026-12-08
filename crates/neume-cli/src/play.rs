//! `neume play <file.neu>`: load a DSL program, start the live
//! runtime, and block on Ctrl-C.
//!
//! The CLI inspects the loaded session to pick a default audition
//! mode (see [`AuditionMode`]):
//!
//! - **Arrangement** files (with `section ...` declarations) play
//!   through their timeline and end naturally.
//! - **Session** files (with `loop ...` declarations) launch their
//!   first loop, which repeats until Ctrl-C.
//! - **Audition** files (just voices, no sections / loops) launch
//!   a synthetic `'default'` scene that holds every voice and
//!   loops.
//!
//! `--scene NAME`, `--loop`, `--no-loop` override these defaults.

use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use clap::Args;
use neume_live::{
    LaunchQuantize, LivePlugins, LiveRuntime, RuntimeOptions, Session,
    live_plugins::from_program as live_plugins_from_program,
};
use serde_json::{Value, json};

use crate::CliError;
use neume_dsl::lifecycle::HookPhase;

/// Arguments for `neume play`.
#[derive(Args, Debug)]
pub struct PlayArgs {
    /// Path to a `.neu` source file. Required unless `--list-devices`
    /// is given.
    #[arg(required_unless_present = "list_devices")]
    pub file: Option<PathBuf>,
    /// Additional external MIDI port substrings to open
    /// (case-insensitive). May be repeated.
    #[arg(long = "midi", value_name = "SUBSTRING")]
    pub midi_ports: Vec<String>,
    /// Override the BPM (otherwise `@bpm` from the file is used).
    #[arg(long, value_name = "BPM")]
    pub bpm: Option<f64>,
    /// List available CPAL input/output devices and configurations, then exit.
    #[arg(long = "list-devices")]
    pub list_devices: bool,
    /// Emit the audio device catalog as JSON. Requires `--list-devices`.
    #[arg(long = "json", requires = "list_devices")]
    pub device_json: bool,
    /// Explicit audio profile for live playback. Offline rendering does not
    /// require a physical audio profile.
    #[arg(
        long = "audio-profile",
        value_name = "PATH",
        conflicts_with_all = ["project_specification", "render_to"]
    )]
    pub audio_profile: Option<PathBuf>,
    /// Declarative project specification selecting the live audio profile.
    /// Requires a lock so project-selected bytes are verified before parsing.
    #[arg(
        long = "project-specification",
        value_name = "PATH",
        requires = "project_lock",
        conflicts_with_all = ["audio_profile", "render_to"]
    )]
    pub project_specification: Option<PathBuf>,
    /// Deterministic project lock paired with `--project-specification`.
    #[arg(
        long = "project-lock",
        value_name = "PATH",
        requires = "project_specification",
        conflicts_with_all = ["audio_profile", "render_to"]
    )]
    pub project_lock: Option<PathBuf>,
    /// Override the persistent output identity as `BACKEND:BACKEND_DEVICE_ID`.
    #[arg(long = "audio-device", value_name = "BACKEND:ID")]
    pub audio_device: Option<String>,
    /// Override the output sample rate.
    #[arg(long = "audio-rate", value_name = "HZ")]
    pub audio_rate: Option<u32>,
    /// Override the fixed output buffer size.
    #[arg(long = "audio-buffer", value_name = "FRAMES")]
    pub audio_buffer: Option<u32>,
    /// Override the output sample format: `f32`, `i16`, or `u16`.
    #[arg(long = "audio-format", value_name = "FORMAT")]
    pub audio_format: Option<String>,
    /// Override the output channel count.
    #[arg(long = "audio-channels", value_name = "COUNT")]
    pub audio_channels: Option<u16>,
    /// Replace output roles with repeated zero-based `CHANNEL=ROLE` entries.
    #[arg(long = "audio-role", value_name = "CHANNEL=ROLE")]
    pub audio_roles: Vec<String>,
    /// Explicitly enable the profile's input stream.
    #[arg(long = "audio-input", conflicts_with = "no_audio_input")]
    pub audio_input: bool,
    /// Explicitly disable the profile's input stream.
    #[arg(long = "no-audio-input")]
    pub no_audio_input: bool,
    /// Override the persistent input identity as `BACKEND:BACKEND_DEVICE_ID`.
    #[arg(long = "audio-input-device", value_name = "BACKEND:ID")]
    pub audio_input_device: Option<String>,
    /// Override the input sample rate.
    #[arg(long = "audio-input-rate", value_name = "HZ")]
    pub audio_input_rate: Option<u32>,
    /// Override the fixed input buffer size.
    #[arg(long = "audio-input-buffer", value_name = "FRAMES")]
    pub audio_input_buffer: Option<u32>,
    /// Override the input sample format: `f32`, `i16`, or `u16`.
    #[arg(long = "audio-input-format", value_name = "FORMAT")]
    pub audio_input_format: Option<String>,
    /// Override the input channel count.
    #[arg(long = "audio-input-channels", value_name = "COUNT")]
    pub audio_input_channels: Option<u16>,
    /// Replace input roles with repeated zero-based `CHANNEL=ROLE` entries.
    #[arg(long = "audio-input-role", value_name = "CHANNEL=ROLE")]
    pub audio_input_roles: Vec<String>,
    /// Disable the built-in synth (use external MIDI only).
    #[arg(long)]
    pub no_synth: bool,
    /// Force looping playback. For arrangement files, the
    /// runtime schedules the entire arrangement a second time so
    /// the piece repeats once. For session / audition files,
    /// looping is already the default and the flag is a no-op.
    #[arg(long, conflicts_with = "no_loop")]
    pub r#loop: bool,
    /// Force one-shot playback. For arrangement files, no effect
    /// (sections are already one-shot). For session / audition
    /// files, the launched scene plays once and ends rather than
    /// looping.
    #[arg(long = "no-loop")]
    pub no_loop: bool,
    /// Launch a specific scene by name or index on start. Without
    /// this flag, the CLI auto-detects the audition mode from the
    /// loaded session.
    #[arg(long, value_name = "NAME_OR_INDEX")]
    pub scene: Option<String>,
    /// Render the program to a 16-bit stereo WAV file at the given
    /// path instead of opening a live audio device. Useful for
    /// regression-testing examples (peak / RMS measurement) and for
    /// rendering plugin-instrument sessions on headless machines.
    /// The render runs in tight-loop mode at 48 kHz with a 512-frame
    /// block size; duration is taken from `--seconds`.
    #[arg(short = 'o', long = "output", value_name = "WAV_PATH")]
    pub render_to: Option<PathBuf>,
    /// Also write the canonical, non-overlapping contributions to the master
    /// input and a `stems.neume-stems.json` manifest into this directory.
    /// Requires `--output`.
    #[arg(long = "stems", value_name = "DIRECTORY", requires = "render_to")]
    pub stem_directory: Option<PathBuf>,
    /// Render duration in seconds. Defaults to the arrangement's
    /// total bar length at the file's BPM, or 16 seconds for
    /// session-mode files. Ignored when `--output` is not given.
    #[arg(long = "seconds", value_name = "SECS")]
    pub render_seconds: Option<f32>,
    /// Apply a `.neume-project` file's runtime overrides on start.
    /// The project's `source_file` is informational; the source we
    /// load is always the positional `<FILE>` argument. SHA mismatch
    /// surfaces a warning but apply still runs. This performance snapshot is
    /// distinct from `--project-specification` and `--project-lock`, which
    /// verify declarative environment content and select an audio profile.
    #[arg(long = "project", value_name = "PATH")]
    pub project: Option<PathBuf>,
    /// Force the click track on. Overrides the file's `@click`
    /// directive. Mutually exclusive with `--no-click`.
    #[arg(long = "click", conflicts_with = "no_click")]
    pub click: bool,
    /// Force the click track off. Overrides the file's `@click`
    /// directive. Mutually exclusive with `--click`.
    #[arg(long = "no-click")]
    pub no_click: bool,
    /// Arm a count-in of the given number of bars before the
    /// transport unfreezes. Overrides the file's `@count-in`.
    #[arg(long = "count-in", value_name = "BARS")]
    pub count_in: Option<u32>,
    /// Open an extra MIDI input port at start, as if the source had
    /// declared `input <name> : midi '<PORT>'`. The flag value has the
    /// form `<name>=<port>` or `<name>=<port>@<channel>`. May be
    /// repeated.
    #[arg(long = "midi-in", value_name = "NAME=PORT[@CHANNEL]")]
    pub midi_in: Vec<String>,
    /// Install an extra route at start, as if the source had declared
    /// `route ...`. The flag value is parsed as a single
    /// `route` statement (without the leading `route` keyword): for
    /// example `--midi-route "keys cc 1 -> lead.'Cutoff'"`. May be
    /// repeated.
    #[arg(long = "midi-route", value_name = "EXPR")]
    pub midi_route: Vec<String>,
    /// Become a MIDI clock master on this port substring (sends 24 PPQ
    /// clock + Start/Stop/Continue/SPP to the matching output). When
    /// set, overrides any `@midi-clock master` declaration in the file.
    #[arg(long = "midi-clock-master", value_name = "PORT")]
    pub midi_clock_master: Option<String>,
    /// Slave to an external MIDI clock master on this port substring
    /// (the live transport follows incoming clock + transport bytes
    /// via a 2nd-order PLL). When set, overrides any
    /// `@midi-clock slave` declaration in the file.
    #[arg(long = "midi-clock-slave", value_name = "PORT")]
    pub midi_clock_slave: Option<String>,
}

/// Resolved audition mode derived from a [`Session`] and the
/// CLI's loop flags.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AuditionMode {
    /// Arrangement timeline plays through; nothing extra is launched
    /// on start. `LiveRuntime::start` pre-queues the arrangement.
    Arrangement,
    /// Arrangement plays through and then wraps once.
    ArrangementLoop,
    /// One named or indexed scene is launched and loops.
    SceneLoop { scene_index: usize },
    /// One named or indexed scene is launched and plays once.
    SceneOnce { scene_index: usize },
}

/// Dispatch entry point.
pub fn run(args: &PlayArgs) -> Result<(), CliError> {
    run_with_output(args, false, false)
}

/// Dispatch with global progress-output controls.
pub fn run_with_output(args: &PlayArgs, quiet: bool, verbose: bool) -> Result<(), CliError> {
    if args.list_devices {
        return list_devices(args.device_json);
    }
    // Validate CLI-only input before reading source/project files or
    // activating plugin hosts, so a usage error cannot be masked by
    // unrelated I/O and has no runtime side effects.
    let mut extra_midi_inputs: Vec<(String, String, Option<u8>)> = Vec::new();
    for spec in &args.midi_in {
        extra_midi_inputs.push(parse_midi_input_spec(spec)?);
    }
    let audio_overrides = parse_audio_overrides(args)?;
    // clap enforces `required_unless_present = "list_devices"`, so the
    // file is present on every path that reaches here.
    let file = args
        .file
        .as_ref()
        .expect("clap requires <FILE> unless --list-devices");

    let loaded = crate::source::load_program(file)?;
    let source_bytes = loaded.bytes;
    let program = loaded.program;
    let session_name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("session")
        .to_owned();
    let mut session =
        crate::source::session_from_program(&program, &session_name).map_err(|e| match e {
            neume_live::FromProgramError::Schedule(s) => CliError::Schedule(s),
            other => CliError::Io(std::io::Error::other(other.to_string())),
        })?;

    let mode = resolve_mode(&session, args)?;
    let phases = if args.render_to.is_some() {
        &[HookPhase::Compile, HookPhase::Load, HookPhase::Export][..]
    } else {
        &[HookPhase::Compile, HookPhase::Load][..]
    };
    let hooks = crate::source::stage_hooks(&program, &loaded.source, &loaded.path, phases)?;
    // Apply --no-loop / --loop to the in-memory session before
    // moving it into the runtime. For scene-loop overrides we flip
    // each clip's `loop_ticks` so the launcher's self-requeue does
    // (or does not) fire.
    apply_loop_override(&mut session, mode);
    // CLI click / count-in overrides. The flags are inert when the
    // user did not pass them, so a program with its own `@click` /
    // `@count-in` directives keeps its declared defaults.
    if args.click {
        session.click_default_enabled = true;
    }
    if args.no_click {
        session.click_default_enabled = false;
    }
    if let Some(bars) = args.count_in {
        session.count_in_bars = bars;
    }

    // Load the project file early so we can layer its mixer / send /
    // plugin overrides onto the in-memory session before either the
    // live runtime or the offline render path consumes it. Project
    // failures (missing file, version too new, JSON parse) are fatal;
    // SHA mismatches only print a warning.
    let project_loaded: Option<neume_live::Project> = match args.project.as_ref() {
        Some(path) => {
            let p = neume_live::Project::load(path).map_err(map_project_err)?;
            let actual_sha = neume_live::sha256_hex(&source_bytes);
            if actual_sha != p.source_sha256 {
                emit_play_warning(
                    "project_source_digest_mismatch",
                    format!(
                        "neume play: project SHA mismatch (expected {}, got {}); applying anyway",
                        p.source_sha256, actual_sha
                    ),
                );
            }
            apply_project_to_session(&p, &mut session);
            // Reconstruct any persisted audio takes into the session so
            // launching plays the reloaded samples. Resolve relative
            // take WAV paths against the project file's directory.
            let base_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
            for d in p.inject_takes(&mut session, base_dir) {
                emit_play_warning(
                    "project_take_restore",
                    format!("neume play: project take: {}", d.summary()),
                );
            }
            Some(p)
        }
        None => None,
    };

    // Build the plugin-instrument sidecar. This opens every plugin
    // bus referenced by the program, pre-activates each host, and
    // compiles every `param ... = ...` mapping. Failures are
    // collected as diagnostics rather than aborting the load.
    let plugins = live_plugins_from_program(&program, &mut session);
    let plugin_track_names: Vec<(String, String, String)> = session
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(idx, track)| {
            plugins
                .instruments
                .get(idx)
                .and_then(Option::as_ref)
                .map(|host| {
                    (
                        track.name.clone(),
                        host.plugin_name().to_owned(),
                        host.plugin_vendor().to_owned(),
                    )
                })
        })
        .collect();
    let param_mapping_count = plugins.param_mappings.len();
    let plugin_diagnostics = plugins.diagnostics.clone();

    // Schedule once before runtime start so we can surface metadata
    // and feature counts in the banner. The runtime re-schedules
    // internally; this is a cheap second pass over the same program.
    let sched = neume_standard::schedule(&program).ok();
    let file_bpm = sched.as_ref().map_or(0.0, |s| s.bpm);
    // Parse `--midi-route` expressions by re-using the DSL parser on
    // a synthetic single-statement program.
    let mut extra_midi_routes: Vec<neume_live::InputRoute> = Vec::new();
    for expr in &args.midi_route {
        let src = format!("route {expr}\n");
        let prog = neume_dsl::parse(&src).map_err(|_| {
            CliError::Io(std::io::Error::other(format!(
                "could not parse --midi-route expression `{expr}`",
            )))
        })?;
        for stmt in &prog.statements {
            if matches!(stmt, neume_dsl::Stmt::PerformanceRouteDecl { .. }) {
                return Err(CliError::Io(std::io::Error::other(
                    "declare performance macro bindings in the score",
                )));
            }
            if let neume_dsl::Stmt::RouteDecl {
                source,
                filter,
                target,
                mapping,
                ..
            } = stmt
            {
                if mapping.is_some()
                    || matches!(target, neume_dsl::ast::RouteTarget::SceneBank { .. })
                {
                    return Err(CliError::Io(std::io::Error::other(
                        "declare routes with using in the score",
                    )));
                }
                extra_midi_routes.push(neume_live::InputRoute {
                    source: source.clone(),
                    filter: filter.clone(),
                    target: target.clone(),
                    cc_map: None,
                    cc_state: 0,
                    cc_selection: None,
                });
            }
        }
    }

    let mut options = RuntimeOptions {
        external_midi_ports: args.midi_ports.clone(),
        enable_builtin_synth: !args.no_synth,
        initial_bpm: args.bpm.unwrap_or(file_bpm),
        auto_start_arrangement: matches!(
            mode,
            AuditionMode::Arrangement | AuditionMode::ArrangementLoop
        ),
        loop_arrangement: matches!(mode, AuditionMode::ArrangementLoop),
        audio_profile: None,
        audio_overrides,
        audio_input_buffer_frames: 8192,
        extra_midi_inputs,
        extra_midi_routes,
        midi_clock_master: args.midi_clock_master.clone(),
        midi_clock_slave: args.midi_clock_slave.clone(),
        device_profile_dir: file
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("devices"),
    };

    // Branch: offline render to a WAV file, or open the live device.
    if let Some(wav_path) = args.render_to.clone() {
        run_render_to_wav(
            session,
            plugins,
            &options,
            mode,
            sched.as_ref(),
            &plugin_track_names,
            param_mapping_count,
            &plugin_diagnostics,
            &wav_path,
            args.stem_directory.as_deref(),
            args.render_seconds,
            quiet,
            verbose,
            project_loaded.as_ref(),
        )?;
        crate::source::emit_hooks(hooks);
        return Ok(());
    }

    options.audio_profile = Some(load_application_audio_profile(args)?.ok_or_else(|| {
        CliError::Usage(
            "live playback requires --audio-profile PATH or both --project-specification PATH and --project-lock PATH"
                .to_owned(),
        )
    })?);

    let mut runtime = LiveRuntime::start_with_plugins(session, plugins, &options)
        .map_err(|e| map_runtime_err(&e))?;
    if let Some(project) = project_loaded.as_ref() {
        for diagnostic in runtime.restore_project_plugin_states(project) {
            emit_play_warning(
                "project_plugin_state_restore",
                format!("neume play: project plugin state: {}", diagnostic.summary()),
            );
        }
        let actual_sha = neume_live::sha256_hex(&source_bytes);
        let diagnostics = project.apply_with_source(&runtime, &actual_sha);
        for d in &diagnostics {
            emit_play_warning(
                "project_apply",
                format!("neume play: project: {}", d.summary()),
            );
        }
    }
    crate::source::emit_hooks(hooks);

    let audio_report = runtime.audio_report();
    let output = &audio_report.negotiated.output;
    emit_play_status(
        "audio_output",
        format!(
            "neume play: audio output {}:{} at {} Hz, {} channels, {:?}, buffer {:?}; built-in synth {}",
            output.device.backend,
            output.device.backend_device_id,
            output.sample_rate_hz,
            output.channels,
            output.sample_format,
            output.buffer_frames,
            if args.no_synth { "off" } else { "on" }
        ),
    );
    if let Some(input) = &audio_report.negotiated.input {
        emit_play_status(
            "audio_input",
            format!(
                "neume play: audio input {}:{} at {} Hz, {} channels, {:?}, buffer {:?}",
                input.device.backend,
                input.device.backend_device_id,
                input.sample_rate_hz,
                input.channels,
                input.sample_format,
                input.buffer_frames
            ),
        );
    }
    let clock_snapshot = runtime.snapshot();
    crate::runtime_projection::drain(&runtime);
    emit_play_status(
        "audio_clock",
        format!(
            "neume play: audio clock {}",
            clock_snapshot.audio_clock_mode.as_str()
        ),
    );
    if let Some(neume_rt::AudioDuplexClockPolicy::IndependentBounded { tuning }) =
        audio_report.requested.clock.value
    {
        emit_play_status(
            "audio_input_bridge",
            format!(
                "neume play: input bridge capacity {} frames, target {}, correction limit {} ppm",
                tuning.capacity_frames, tuning.target_fill_frames, tuning.max_correction_ppm
            ),
        );
    }
    for fallback in &audio_report.fallbacks {
        emit_play_warning(
            "audio_fallback",
            format!(
                "neume play: audio fallback {:?}.{:?}: {} -> {} ({:?})",
                fallback.direction,
                fallback.field,
                fallback.requested,
                fallback.negotiated,
                fallback.action
            ),
        );
    }
    let ports = runtime.external_midi_ports();
    if ports.is_empty() {
        emit_play_status(
            "external_midi_ports",
            "neume play: external MIDI ports: (none)",
        );
    } else {
        emit_play_status(
            "external_midi_ports",
            format!("neume play: external MIDI ports: {}", ports.join(", ")),
        );
    }
    emit_play_status(
        "audition_mode",
        format!("neume play: mode {}", describe_mode(mode)),
    );
    print_plugin_banner(
        &plugin_track_names,
        param_mapping_count,
        &plugin_diagnostics,
    );
    #[allow(clippy::similar_names)]
    if let Some(plan) = &sched {
        if !plan.title.is_empty() || !plan.composer.is_empty() || !plan.album.is_empty() {
            let mut meta_parts: Vec<String> = Vec::new();
            if !plan.title.is_empty() {
                meta_parts.push(format!("\u{201C}{}\u{201D}", plan.title));
            }
            if !plan.composer.is_empty() {
                meta_parts.push(format!("by {}", plan.composer));
            }
            if !plan.album.is_empty() {
                meta_parts.push(format!("({})", plan.album));
            }
            emit_play_status(
                "composition_metadata",
                format!("neume play: {}", meta_parts.join(" ")),
            );
        }
        let auto_cues = plan.cue_triggers.len();
        let manual_cues = plan.cues.len();
        let lfo_count = plan.modulations.len();
        let auto_count = plan.automations.len();
        let overrides = plan
            .sections
            .iter()
            .filter(|p| p.theory_override.is_some())
            .count();
        if auto_cues + manual_cues + lfo_count + auto_count + overrides > 0 {
            emit_play_status(
                "schedule_features",
                format!(
                    "neume play: cues {manual_cues} ({auto_cues} auto-fire), modulations {lfo_count}, automations {auto_count}, theory overrides {overrides}",
                ),
            );
        }
    }
    emit_play_status("operator_instruction", "neume play: press Ctrl-C to stop");

    // Drop quantize so a scene-launch fires at tick 0 rather than
    // waiting for the next bar boundary. Arrangement clips have
    // exact-tick scheduling already.
    runtime.set_launch_quantize(LaunchQuantize::None);
    runtime.play();

    match mode {
        AuditionMode::Arrangement | AuditionMode::ArrangementLoop => {
            // Auto-scheduled by LiveRuntime::start.
        }
        AuditionMode::SceneLoop { scene_index } | AuditionMode::SceneOnce { scene_index } => {
            runtime.launch_scene(scene_index);
            emit_play_status(
                "scene_launch",
                format!("neume play: launched scene {scene_index}"),
            );
        }
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_handler = stop_flag.clone();
    ctrlc::set_handler(move || {
        stop_handler.store(true, Ordering::SeqCst);
    })
    .map_err(|e| CliError::Io(std::io::Error::other(format!("ctrl-c handler: {e}"))))?;

    let mut last_block_count = 0_usize;
    let mut last_recovery_probe: Option<neume_rt::AudioRecoveryProbe> = None;
    let mut last_exact_attempt: Option<Instant> = None;
    let mut last_recovery_error: Option<String> = None;
    let stderr_is_tty =
        std::io::stderr().is_terminal() && crate::diagnostic::permits_terminal_animation();
    let mut status_line_open = false;
    while !stop_flag.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(250));
        let recovery_probe = runtime.poll_audio_fault();
        if recovery_probe != last_recovery_probe {
            if let Some(probe) = recovery_probe.as_ref() {
                if status_line_open {
                    eprintln!();
                    status_line_open = false;
                }
                project_audio_recovery_probe(probe).emit();
            }
            last_recovery_probe.clone_from(&recovery_probe);
            last_recovery_error = None;
        }
        if should_attempt_exact_recovery(
            recovery_probe.as_ref(),
            last_exact_attempt,
            Instant::now(),
        ) {
            last_exact_attempt = Some(Instant::now());
            let profile = options
                .audio_profile
                .as_ref()
                .expect("live playback requires a loaded audio profile");
            match runtime.recover_audio_exact(profile, &options.audio_overrides) {
                Ok(report) => {
                    if status_line_open {
                        eprintln!();
                        status_line_open = false;
                    }
                    let details = audio_recovery_report_details(&report);
                    emit_play_status_with_details(
                        "audio_recovery",
                        audio_recovery_report_status(&report),
                        &details,
                    );
                    last_recovery_probe = None;
                    last_recovery_error = None;
                }
                Err(error) => {
                    let error = error.to_string();
                    let message = format!(
                        "neume play: audio_recovery status=recovery_failed action=wait error={}",
                        json_string(&error)
                    );
                    if last_recovery_error.as_deref() != Some(&message) {
                        if status_line_open {
                            eprintln!();
                            status_line_open = false;
                        }
                        let details = audio_recovery_failure_details(&error);
                        emit_play_warning_with_details(
                            "audio_recovery_failed",
                            message.clone(),
                            &details,
                        );
                        last_recovery_error = Some(message);
                    }
                }
            }
        }
        let snap = runtime.snapshot();
        crate::runtime_projection::drain(&runtime);
        if snap.block_count != last_block_count {
            last_block_count = snap.block_count;
            if verbose {
                let clock = snap.audio_clock_bridge.map_or_else(
                    || snap.audio_clock_mode.as_str().to_owned(),
                    |bridge| {
                        format!(
                            "{} {} ppm fill {}",
                            snap.audio_clock_mode.as_str(),
                            bridge.correction_ppm,
                            bridge.fill_frames
                        )
                    },
                );
                emit_play_status(
                    "runtime_snapshot",
                    format!(
                        "tick {:>8} | bpm {:>6.2} | voices {:>2} | peak L {:.2} R {:.2} | clock {}",
                        snap.transport_tick,
                        snap.bpm,
                        snap.voice_count,
                        snap.peak_l,
                        snap.peak_r,
                        clock,
                    ),
                );
            } else if stderr_is_tty && !quiet {
                eprint!(
                    "\rtick {:>8} | bpm {:>6.2} | voices {:>2} | peak L {:.2} R {:.2}",
                    snap.transport_tick, snap.bpm, snap.voice_count, snap.peak_l, snap.peak_r,
                );
                let _ = std::io::stderr().flush();
                status_line_open = true;
            }
        }
    }

    if status_line_open {
        eprintln!();
    }
    emit_play_status("transport_stop", "neume play: stopping...");
    runtime.stop();
    std::thread::sleep(Duration::from_millis(150));
    crate::runtime_projection::drain(&runtime);
    runtime.shutdown();
    Ok(())
}

fn should_attempt_exact_recovery(
    probe: Option<&neume_rt::AudioRecoveryProbe>,
    last_attempt: Option<Instant>,
    now: Instant,
) -> bool {
    matches!(probe, Some(neume_rt::AudioRecoveryProbe::ExactReopenReady))
        && last_attempt.is_none_or(|attempt| now.duration_since(attempt) >= Duration::from_secs(1))
}

fn audio_recovery_probe_status(probe: &neume_rt::AudioRecoveryProbe) -> String {
    match probe {
        neume_rt::AudioRecoveryProbe::ExactReopenReady => {
            "neume play: audio_recovery status=exact_reopen_ready action=recover_exact".to_owned()
        }
        neume_rt::AudioRecoveryProbe::DeviceAbsent {
            endpoints,
            available_replacements,
        } => {
            let missing = endpoints
                .iter()
                .map(|endpoint| {
                    format!(
                        "direction={} backend={} backend_device_id={}",
                        audio_direction_name(endpoint.direction),
                        json_string(&endpoint.backend),
                        json_string(&endpoint.backend_device_id),
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!(
                "neume play: audio_recovery status=device_absent missing=[{missing}] available_replacements={available_replacements} action=wait"
            )
        }
        neume_rt::AudioRecoveryProbe::ConfigurationChanged { diagnostic } => format!(
            "neume play: audio_recovery status=configuration_changed action=blocked diagnostic={}",
            json_string(diagnostic)
        ),
    }
}

fn audio_recovery_probe_details(probe: &neume_rt::AudioRecoveryProbe) -> Value {
    json!({
        "phase": "probe",
        "action": match probe {
            neume_rt::AudioRecoveryProbe::ExactReopenReady => "recover_exact",
            neume_rt::AudioRecoveryProbe::DeviceAbsent { .. } => "wait",
            neume_rt::AudioRecoveryProbe::ConfigurationChanged { .. } => "blocked",
        },
        "probe": probe,
    })
}

#[derive(Debug)]
struct AudioRecoveryProbeProjection {
    warning: bool,
    message: String,
    details: Value,
}

impl AudioRecoveryProbeProjection {
    fn emit(self) {
        if self.warning {
            emit_play_warning_with_details("audio_recovery", self.message, &self.details);
        } else {
            emit_play_status_with_details("audio_recovery", self.message, &self.details);
        }
    }
}

fn project_audio_recovery_probe(
    probe: &neume_rt::AudioRecoveryProbe,
) -> AudioRecoveryProbeProjection {
    AudioRecoveryProbeProjection {
        warning: !matches!(probe, neume_rt::AudioRecoveryProbe::ExactReopenReady),
        message: audio_recovery_probe_status(probe),
        details: audio_recovery_probe_details(probe),
    }
}

fn audio_recovery_report_status(report: &neume_rt::AudioRecoveryReport) -> String {
    audio_recovery_report_fields_status(
        report.gap_ns,
        report.operator_approved_change,
        report.transport_resumed,
        report.transport_and_session_revision_preserved,
        report.stale_commands_discarded_before_report,
        report.stale_input_events_discarded_before_report,
        report.notes_silenced,
    )
}

fn audio_recovery_report_fields_status(
    gap_ns: u64,
    operator_approved_change: bool,
    transport_resumed: bool,
    transport_and_session_revision_preserved: bool,
    stale_commands_discarded_before_report: usize,
    stale_input_events_discarded_before_report: usize,
    notes_silenced: bool,
) -> String {
    format!(
        "neume play: audio_recovery status=recovered gap_ns={gap_ns} configuration={} transport_resumed={transport_resumed} transport_and_session_revision_preserved={transport_and_session_revision_preserved} stale_commands_discarded_before_report={stale_commands_discarded_before_report} stale_input_events_discarded_before_report={stale_input_events_discarded_before_report} notes_silenced={notes_silenced}",
        if operator_approved_change {
            "approved_change"
        } else {
            "exact"
        }
    )
}

fn audio_recovery_report_details(report: &neume_rt::AudioRecoveryReport) -> Value {
    let report = serde_json::to_value(report).expect("audio recovery reports must serialize");
    audio_recovery_report_details_from_value(&report)
}

fn audio_recovery_report_details_from_value(report: &Value) -> Value {
    json!({
        "phase": "complete",
        "action": "recovered",
        "report": report,
    })
}

fn audio_recovery_failure_details(error: &str) -> Value {
    json!({
        "phase": "recover_exact",
        "action": "wait",
        "error": error,
    })
}

fn emit_play_status(kind: &'static str, message: impl Into<String>) {
    crate::DiagnosticEmitter::current().status(kind, message);
}

fn emit_play_warning(kind: &'static str, message: impl Into<String>) {
    crate::DiagnosticEmitter::current().warning(kind, message);
}

fn emit_play_status_with_details(kind: &'static str, message: impl Into<String>, details: &Value) {
    crate::DiagnosticEmitter::current().status_with_details(kind, message, details);
}

fn emit_play_warning_with_details(kind: &'static str, message: impl Into<String>, details: &Value) {
    crate::DiagnosticEmitter::current().warning_with_details(kind, message, details);
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).expect("strings always serialize as JSON")
}

fn parse_midi_input_spec(spec: &str) -> Result<(String, String, Option<u8>), CliError> {
    let (name, rest) = spec.split_once('=').ok_or_else(|| {
        CliError::Usage(format!(
            "--midi-in expects `<name>=<port>[@<channel>]`, got `{spec}`"
        ))
    })?;
    let (port, channel) = match rest.split_once('@') {
        Some((port, raw_channel)) => {
            let channel: u8 = raw_channel.parse().map_err(|_| {
                CliError::Usage(format!(
                    "--midi-in channel must be 1-16, got `{raw_channel}`"
                ))
            })?;
            if !(1..=16).contains(&channel) {
                return Err(CliError::Usage(format!(
                    "--midi-in channel must be 1-16, got `{channel}`"
                )));
            }
            (port, Some(channel))
        }
        None => (rest, None),
    };
    Ok((name.to_owned(), port.to_owned(), channel))
}

fn load_application_audio_profile(
    args: &PlayArgs,
) -> Result<Option<neume_rt::AudioProfile>, CliError> {
    if let Some(path) = &args.audio_profile {
        return crate::load_explicit_audio_profile(path).map(Some);
    }
    let (Some(specification), Some(lock)) = (&args.project_specification, &args.project_lock)
    else {
        return Ok(None);
    };
    let verified =
        neume_project::load_verified_audio_profile(specification, lock)?.ok_or_else(|| {
            CliError::Usage(format!(
                "project specification `{}` has no selected audio profile",
                specification.display()
            ))
        })?;
    let source = std::str::from_utf8(&verified.bytes).map_err(|error| {
        CliError::Runtime(format!(
            "verified audio profile `{}` is not UTF-8: {error}",
            verified.path.display()
        ))
    })?;
    neume_rt::AudioProfile::from_toml(source)
        .map(Some)
        .map_err(|error| CliError::Runtime(error.to_string()))
}

fn parse_audio_overrides(args: &PlayArgs) -> Result<neume_rt::AudioInvocationOverrides, CliError> {
    Ok(neume_rt::AudioInvocationOverrides {
        output: neume_rt::AudioEndpointOverrides {
            device: args
                .audio_device
                .as_deref()
                .map(|value| parse_audio_identity("--audio-device", value))
                .transpose()?,
            sample_rate_hz: args.audio_rate,
            buffer_frames: args.audio_buffer,
            sample_format: args
                .audio_format
                .as_deref()
                .map(|value| parse_audio_format("--audio-format", value))
                .transpose()?,
            channels: args.audio_channels,
            roles: parse_audio_roles("--audio-role", &args.audio_roles)?,
        },
        input: neume_rt::AudioEndpointOverrides {
            device: args
                .audio_input_device
                .as_deref()
                .map(|value| parse_audio_identity("--audio-input-device", value))
                .transpose()?,
            sample_rate_hz: args.audio_input_rate,
            buffer_frames: args.audio_input_buffer,
            sample_format: args
                .audio_input_format
                .as_deref()
                .map(|value| parse_audio_format("--audio-input-format", value))
                .transpose()?,
            channels: args.audio_input_channels,
            roles: parse_audio_roles("--audio-input-role", &args.audio_input_roles)?,
        },
        input_enabled: if args.audio_input {
            Some(true)
        } else if args.no_audio_input {
            Some(false)
        } else {
            None
        },
        clock: None,
        fallback: None,
    })
}

fn parse_audio_identity(
    flag: &str,
    value: &str,
) -> Result<neume_rt::AudioDeviceIdentity, CliError> {
    let (backend, backend_device_id) = value.split_once(':').ok_or_else(|| {
        CliError::Usage(format!(
            "{flag} expects `BACKEND:BACKEND_DEVICE_ID`, got `{value}`"
        ))
    })?;
    if backend.trim().is_empty() || backend_device_id.trim().is_empty() {
        return Err(CliError::Usage(format!(
            "{flag} expects non-empty backend and device identity fields"
        )));
    }
    Ok(neume_rt::AudioDeviceIdentity {
        backend: backend.to_owned(),
        backend_device_id: backend_device_id.to_owned(),
    })
}

fn parse_audio_format(flag: &str, value: &str) -> Result<neume_rt::AudioSampleFormat, CliError> {
    match value {
        "f32" => Ok(neume_rt::AudioSampleFormat::F32),
        "i16" => Ok(neume_rt::AudioSampleFormat::I16),
        "u16" => Ok(neume_rt::AudioSampleFormat::U16),
        _ => Err(CliError::Usage(format!(
            "{flag} expects `f32`, `i16`, or `u16`, got `{value}`"
        ))),
    }
}

fn parse_audio_roles(
    flag: &str,
    values: &[String],
) -> Result<Option<Vec<neume_rt::AudioChannelRole>>, CliError> {
    if values.is_empty() {
        return Ok(None);
    }
    values
        .iter()
        .map(|value| {
            let (channel, role) = value.split_once('=').ok_or_else(|| {
                CliError::Usage(format!("{flag} expects `CHANNEL=ROLE`, got `{value}`"))
            })?;
            let channel = channel.parse::<u16>().map_err(|_| {
                CliError::Usage(format!(
                    "{flag} channel must be a zero-based integer, got `{channel}`"
                ))
            })?;
            if role.trim().is_empty() {
                return Err(CliError::Usage(format!(
                    "{flag} role must not be empty in `{value}`"
                )));
            }
            Ok(neume_rt::AudioChannelRole {
                channel,
                role: role.to_owned(),
                binding: None,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn resolve_mode(session: &Session, args: &PlayArgs) -> Result<AuditionMode, CliError> {
    let explicit_scene = match &args.scene {
        Some(s) => Some(resolve_scene(session, s)?),
        None => None,
    };
    if let Some(idx) = explicit_scene {
        return Ok(if args.no_loop {
            AuditionMode::SceneOnce { scene_index: idx }
        } else {
            AuditionMode::SceneLoop { scene_index: idx }
        });
    }
    // No explicit scene. Pick mode from the session shape.
    if !session.arrangement.is_empty() {
        return Ok(if args.r#loop {
            AuditionMode::ArrangementLoop
        } else {
            AuditionMode::Arrangement
        });
    }
    if !session.scenes.is_empty() {
        let scene_index = 0;
        return Ok(if args.no_loop {
            AuditionMode::SceneOnce { scene_index }
        } else {
            AuditionMode::SceneLoop { scene_index }
        });
    }
    Err(CliError::Usage(
        "session has no arrangement and no scenes; nothing to play".to_owned(),
    ))
}

fn resolve_scene(session: &Session, token: &str) -> Result<usize, CliError> {
    if let Ok(n) = token.parse::<usize>() {
        if n < session.scenes.len() {
            return Ok(n);
        }
        return Err(CliError::Usage(format!(
            "scene index {n} out of range (have {} scene(s))",
            session.scenes.len()
        )));
    }
    session
        .scenes
        .iter()
        .position(|s| s.name == token)
        .ok_or_else(|| {
            CliError::Usage(format!(
                "no scene named `{token}` (available: {})",
                session
                    .scenes
                    .iter()
                    .map(|s| s.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ))
        })
}

fn apply_loop_override(session: &mut Session, mode: AuditionMode) {
    let target = match mode {
        AuditionMode::SceneLoop { scene_index } => Some((scene_index, true)),
        AuditionMode::SceneOnce { scene_index } => Some((scene_index, false)),
        _ => None,
    };
    let Some((scene_index, should_loop)) = target else {
        return;
    };
    for t in &mut session.tracks {
        let Some(slot) = t.clip_slots.get_mut(scene_index) else {
            continue;
        };
        let Some(clip) = slot else { continue };
        match clip {
            neume_live::Clip::Midi {
                pattern,
                loop_ticks,
                ..
            } => {
                if should_loop {
                    let period = pattern.duration_ticks().max(neume_core::ticks::BAR);
                    *loop_ticks = Some(period);
                } else {
                    *loop_ticks = None;
                }
            }
            neume_live::Clip::Audio { looping, .. } => {
                *looping = should_loop;
            }
            neume_live::Clip::Automation {
                loop_ticks,
                span_ticks,
                ..
            } => {
                if should_loop {
                    *loop_ticks = Some(*span_ticks);
                } else {
                    *loop_ticks = None;
                }
            }
        }
    }
}

fn describe_mode(mode: AuditionMode) -> &'static str {
    match mode {
        AuditionMode::Arrangement => "arrangement (plays once, then transport idles)",
        AuditionMode::ArrangementLoop => "arrangement (loops once after the first pass)",
        AuditionMode::SceneLoop { .. } => "scene loop",
        AuditionMode::SceneOnce { .. } => "scene one-shot",
    }
}

fn list_devices(json: bool) -> Result<(), CliError> {
    let catalog = neume_rt::enumerate_audio_devices();
    if json {
        println!("{}", render_audio_catalog_json(&catalog)?);
    } else {
        print!("{}", render_audio_catalog_human(&catalog));
    }
    Ok(())
}

fn render_audio_catalog_json(
    catalog: &neume_rt::AudioDeviceCatalog,
) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(catalog)
}

fn render_audio_catalog_human(catalog: &neume_rt::AudioDeviceCatalog) -> String {
    let mut rendered = String::new();
    let backends = catalog
        .devices
        .iter()
        .map(|device| device.backend.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let _ = writeln!(
        rendered,
        "audio device catalog schema {}: {} device(s) across {} backend(s)",
        catalog.schema_version,
        catalog.devices.len(),
        backends.len()
    );

    for device in &catalog.devices {
        let _ = writeln!(
            rendered,
            "\n{} [{} / {}]",
            device.display_name,
            device.backend,
            audio_direction_name(device.direction)
        );
        let _ = writeln!(rendered, "  catalog id: {}", device.catalog_id);
        let _ = writeln!(
            rendered,
            "  backend device id: {}",
            device
                .backend_device_id
                .as_deref()
                .unwrap_or("(not reported)")
        );
        let _ = writeln!(
            rendered,
            "  identity: {}",
            identity_stability_name(device.identity_stability)
        );
        let _ = writeln!(
            rendered,
            "  availability: {}",
            availability_name(device.availability)
        );
        let _ = writeln!(
            rendered,
            "  defaults: input={}, output={}",
            default_status_name(device.default_input),
            default_status_name(device.default_output)
        );
        if device.configurations.is_empty() {
            rendered.push_str("  configurations: (none reported)\n");
        } else {
            rendered.push_str("  configurations:\n");
            for configuration in &device.configurations {
                let buffer = match configuration.buffer_range {
                    neume_rt::AudioBufferRange::Range {
                        min_frames,
                        max_frames,
                    } => format!("{min_frames}..={max_frames} frames"),
                    neume_rt::AudioBufferRange::Unknown => "unknown".to_owned(),
                };
                let _ = writeln!(
                    rendered,
                    "    {}: {} ch, {}, {}..={} Hz, buffer {}",
                    audio_direction_name(configuration.direction),
                    configuration.channels,
                    configuration.sample_format,
                    configuration.min_sample_rate_hz,
                    configuration.max_sample_rate_hz,
                    buffer
                );
            }
        }
    }

    if !catalog.issues.is_empty() {
        rendered.push_str("\ndiscovery issues:\n");
        for issue in &catalog.issues {
            let id = issue.backend_device_id.as_deref().unwrap_or("host");
            let message = issue.message.replace(['\r', '\n'], " ");
            let _ = writeln!(
                rendered,
                "  {} / {} / {}: {}",
                issue.backend, id, issue.operation, message
            );
        }
    }
    rendered
}

const fn audio_direction_name(direction: neume_rt::AudioDirection) -> &'static str {
    match direction {
        neume_rt::AudioDirection::Input => "input",
        neume_rt::AudioDirection::Output => "output",
        neume_rt::AudioDirection::Duplex => "duplex",
        neume_rt::AudioDirection::Unknown => "unknown",
    }
}

const fn identity_stability_name(stability: neume_rt::AudioIdentityStability) -> &'static str {
    match stability {
        neume_rt::AudioIdentityStability::BackendReportedPersistent => {
            "backend-reported persistent"
        }
        neume_rt::AudioIdentityStability::EnumerationScoped => "enumeration-scoped",
    }
}

const fn availability_name(availability: neume_rt::AudioAvailability) -> &'static str {
    match availability {
        neume_rt::AudioAvailability::Available => "available",
        neume_rt::AudioAvailability::Unavailable => "unavailable",
    }
}

const fn default_status_name(status: neume_rt::AudioDefaultStatus) -> &'static str {
    match status {
        neume_rt::AudioDefaultStatus::Default => "default",
        neume_rt::AudioDefaultStatus::NotDefault => "not-default",
        neume_rt::AudioDefaultStatus::Unknown => "unknown",
    }
}

fn map_runtime_err(err: &neume_live::RuntimeError) -> CliError {
    CliError::Runtime(err.to_string())
}

fn map_project_err(err: neume_live::ProjectError) -> CliError {
    match err {
        neume_live::ProjectError::Json(e) => CliError::Json(e),
        neume_live::ProjectError::Io(e) => CliError::Io(e),
        error @ (neume_live::ProjectError::ProjectTooLarge { .. }
        | neume_live::ProjectError::InvalidPluginState { .. }) => CliError::Io(
            std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()),
        ),
    }
}

/// Apply a project's per-track mixer / send state directly onto a
/// pre-runtime [`Session`]. Used by `--project` in both the live and
/// the offline render paths so the session passed downstream already
/// reflects the project's overrides. Plugin-parameter overrides are
/// **not** applied here; those go through the live runtime after
/// start because plugin hosts only exist as audio-thread state.
/// Apply each project plugin-parameter override directly to the
/// matching plugin host. Used by `--project` so the offline render
/// path (which never opens a command channel) still picks up the
/// overrides. By-name resolution mirrors the live runtime's apply
/// path: the captured parameter name wins, the captured id is a
/// fallback only.
fn apply_project_plugin_params(
    project: &neume_live::Project,
    session: &Session,
    plugins: &mut LivePlugins,
) {
    use std::collections::HashMap;
    let lookup: HashMap<&str, usize> = session
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.as_str(), i))
        .collect();
    for ts in &project.tracks {
        let Some(&idx) = lookup.get(ts.name.as_str()) else {
            continue;
        };
        let Some(slot) = plugins.instruments.get_mut(idx) else {
            continue;
        };
        let Some(host) = slot.as_mut() else {
            continue;
        };
        for ov in &ts.plugin_param_overrides {
            let resolved = host.lookup_param_id(&ov.param_name).or(Some(ov.param_id));
            if let Some(param_id) = resolved {
                let _ = host.set_param(param_id, ov.value);
            }
        }
    }
}

fn apply_project_to_session(project: &neume_live::Project, session: &mut Session) {
    use std::collections::HashMap;
    let name_to_index: HashMap<&str, usize> = session
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.as_str(), i))
        .collect::<HashMap<_, _>>()
        .into_iter()
        .collect();
    // Materialize the (name -> index) map as an owned Vec so the
    // borrow checker is happy mutating tracks below.
    let owned: Vec<(String, usize)> = name_to_index
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
    let lookup: HashMap<String, usize> = owned.into_iter().collect();
    session.launch_quantize = project.transport.launch_quantize;
    for ts in &project.tracks {
        let Some(&idx) = lookup.get(&ts.name) else {
            continue;
        };
        if let Some(track) = session.tracks.get_mut(idx) {
            track.volume_db = ts.volume_db;
            track.pan = ts.pan;
            track.mute = ts.mute;
            track.solo = ts.solo;
            track.armed = ts.arm;
            track.sends.clear();
            for s in &ts.sends {
                if let Some(&target_idx) = lookup.get(&s.target) {
                    track.sends.push(neume_live::SendSlot {
                        target: target_idx,
                        amount_db: s.amount_db,
                        mode: s.mode,
                        enabled: s.enabled,
                    });
                }
            }
        }
    }
}

/// Print plugin-instrument bus + parameter-mapping summary lines.
fn print_plugin_banner(
    plugin_tracks: &[(String, String, String)],
    param_mapping_count: usize,
    diagnostics: &[neume_live::PluginDiagnostic],
) {
    if plugin_tracks.is_empty() {
        if !diagnostics.is_empty() {
            emit_play_status(
                "plugin_instruments",
                "neume play: plugin instruments: (none loaded)",
            );
        }
    } else {
        let summary: Vec<String> = plugin_tracks
            .iter()
            .map(|(track, name, vendor)| format!("{track} -> `{name}` ({vendor})"))
            .collect();
        emit_play_status(
            "plugin_instruments",
            format!("neume play: plugin instruments: {}", summary.join(", ")),
        );
    }
    if param_mapping_count > 0 {
        emit_play_status(
            "plugin_parameter_automation",
            format!("neume play: live parameter automations: {param_mapping_count}"),
        );
    }
    for d in diagnostics {
        emit_play_warning(
            "plugin_load",
            format!("neume play: plugin diagnostic: {}", d.summary()),
        );
    }
}

/// Render the program to a 16-bit stereo WAV at `wav_path` instead of
/// opening a live audio device. Uses
/// [`neume_live::runtime::render_offline`] in a tight loop at 48 kHz /
/// 512-frame blocks. Duration defaults to the arrangement's bar count
/// at the file's BPM, or 16 s for session-only files.
#[allow(clippy::too_many_arguments)]
fn run_render_to_wav(
    mut session: Session,
    mut plugins: LivePlugins,
    options: &RuntimeOptions,
    mode: AuditionMode,
    sched: Option<&neume_dsl::Schedule>,
    plugin_tracks: &[(String, String, String)],
    param_mapping_count: usize,
    diagnostics: &[neume_live::PluginDiagnostic],
    wav_path: &std::path::Path,
    stem_directory: Option<&std::path::Path>,
    user_seconds: Option<f32>,
    quiet: bool,
    verbose: bool,
    project: Option<&neume_live::Project>,
) -> Result<(), CliError> {
    const SAMPLE_RATE: u32 = 48_000;
    const FRAMES_PER_BLOCK: u32 = 512;

    // Pick the render length. Prefer the explicit user override; else
    // compute total bars * quarter-note beats per bar * (60 / bpm).
    // The denominator matters: 16/16 and 4/4 are both four quarter
    // notes long, while 16/4 (for a sixteen-matra cycle) is sixteen.
    let bpm = if options.initial_bpm > 0.0 {
        options.initial_bpm
    } else {
        120.0
    };
    let seconds = if let Some(s) = user_seconds {
        s.max(0.1)
    } else if let Some(plan) = sched {
        let bars = plan
            .sections
            .iter()
            .filter_map(|s| s.range.as_ref().map(|r| r.end))
            .max()
            .unwrap_or(0);
        if bars > 0 {
            let beats = quarter_notes_per_bar(plan.meter);
            (bars as f64 * beats * 60.0 / bpm) as f32 + 1.0
        } else {
            16.0
        }
    } else {
        16.0
    };
    let total_frames = (f64::from(seconds) * f64::from(SAMPLE_RATE)).ceil() as u64;
    let mut render_options = options.clone();
    prepare_offline_launch(&mut session, &mut render_options, mode);
    plugins
        .prepare_for_device(
            session.tracks.len(),
            SAMPLE_RATE as f32,
            FRAMES_PER_BLOCK as usize,
        )
        .map_err(|error| CliError::Runtime(error.to_string()))?;
    if let Some(project) = project {
        for diagnostic in project.restore_plugin_states(&session, &mut plugins) {
            emit_play_warning(
                "project_plugin_state_restore",
                format!("neume play: project plugin state: {}", diagnostic.summary()),
            );
        }
        apply_project_plugin_params(project, &session, &mut plugins);
    }

    emit_play_status(
        "offline_render_start",
        format!(
            "neume play: offline render -> {} ({:.2} s @ {} Hz, {} frames)",
            wav_path.display(),
            seconds,
            SAMPLE_RATE,
            total_frames,
        ),
    );
    print_plugin_banner(plugin_tracks, param_mapping_count, diagnostics);

    let mut progress = crate::progress::ProgressReporter::new(
        "neume play: rendering",
        quiet,
        verbose,
        SAMPLE_RATE,
    );
    let samples = if let Some(directory) = stem_directory {
        let selection = neume_live::StemSelection::master_contributions(&session)
            .map_err(|error| CliError::Runtime(error.to_string()))?;
        let render = neume_live::runtime::render_offline_with_stems_and_progress(
            session,
            plugins,
            &render_options,
            SAMPLE_RATE,
            FRAMES_PER_BLOCK,
            total_frames,
            &selection,
            &mut |done, total| progress.update(done, total),
        )
        .map_err(|error| map_runtime_err(&error))?;

        std::fs::create_dir_all(directory)?;
        for (entry, stem) in render.manifest.stems.iter().zip(&render.stems) {
            debug_assert_eq!(entry.id, stem.id);
            neume_live::runtime::write_stereo_wav(
                &directory.join(&entry.relative_path),
                &stem.samples,
                SAMPLE_RATE,
            )?;
        }
        std::fs::write(
            directory.join("stems.neume-stems.json"),
            render.manifest.to_canonical_json()?,
        )?;
        emit_play_status(
            "offline_stems_complete",
            format!(
                "neume play: wrote {} aligned stems and manifest to {}",
                render.stems.len(),
                directory.display()
            ),
        );
        render.master
    } else {
        neume_live::runtime::render_offline_with_progress(
            session,
            plugins,
            &render_options,
            SAMPLE_RATE,
            FRAMES_PER_BLOCK,
            total_frames,
            &mut |done, total| progress.update(done, total),
        )
        .map_err(|error| map_runtime_err(&error))?
    };

    neume_live::runtime::write_stereo_wav(wav_path, &samples, SAMPLE_RATE)?;

    let (peak, rms) = peak_and_rms(&samples);
    emit_play_status(
        "offline_render_complete",
        format!("neume play: render complete; peak {peak:.4}, rms {rms:.4}"),
    );
    Ok(())
}

/// Offline rendering has no command channel through which the CLI can issue
/// the live path's initial `LaunchScene`. Represent a selected scene as a
/// one-entry arrangement so the shared renderer launches it at tick zero.
fn prepare_offline_launch(session: &mut Session, options: &mut RuntimeOptions, mode: AuditionMode) {
    let scene_index = match mode {
        AuditionMode::SceneLoop { scene_index } | AuditionMode::SceneOnce { scene_index } => {
            scene_index
        }
        AuditionMode::Arrangement | AuditionMode::ArrangementLoop => return,
    };
    let name = session
        .scenes
        .get(scene_index)
        .map_or_else(|| "offline scene".to_owned(), |scene| scene.name.clone());
    session.arrangement = vec![neume_live::ArrangementSection {
        name,
        start_bar: 0,
        end_bar: 1,
        scene_index,
        strategy: String::new(),
        scene_tag: String::new(),
        intensity: None,
        click: None,
    }];
    options.auto_start_arrangement = true;
    options.loop_arrangement = false;
}

fn peak_and_rms(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut peak = 0.0_f32;
    let mut sum_sq = 0.0_f64;
    for s in samples {
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        sum_sq += f64::from(*s) * f64::from(*s);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    (peak, rms)
}

fn quarter_notes_per_bar(meter: Option<(u32, u32)>) -> f64 {
    meter.map_or(4.0, |(beats, beat_unit)| {
        f64::from(beats.max(1)) * 4.0 / f64::from(beat_unit.max(1))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use neume_core::Pattern;
    use neume_live::track::Track;
    use neume_live::{ArrangementSection, Clip, Scene, Session};

    use crate::{Cli, Command};

    fn audio_catalog_fixture() -> neume_rt::AudioDeviceCatalog {
        neume_rt::AudioDeviceCatalog {
            schema_version: neume_rt::AUDIO_DEVICE_CATALOG_SCHEMA_VERSION,
            devices: vec![neume_rt::AudioDeviceDescriptor {
                catalog_id: "coreaudio:fixture-id".to_owned(),
                backend_device_id: Some("coreaudio:fixture-id".to_owned()),
                identity_stability: neume_rt::AudioIdentityStability::BackendReportedPersistent,
                backend: "coreaudio".to_owned(),
                direction: neume_rt::AudioDirection::Duplex,
                display_name: "Studio Interface".to_owned(),
                availability: neume_rt::AudioAvailability::Available,
                default_input: neume_rt::AudioDefaultStatus::Default,
                default_output: neume_rt::AudioDefaultStatus::Default,
                configurations: vec![neume_rt::AudioSupportedConfig {
                    direction: neume_rt::AudioDirection::Output,
                    channels: 8,
                    sample_format: "f32".to_owned(),
                    min_sample_rate_hz: 44_100,
                    max_sample_rate_hz: 96_000,
                    buffer_range: neume_rt::AudioBufferRange::Range {
                        min_frames: 64,
                        max_frames: 1024,
                    },
                }],
            }],
            issues: Vec::new(),
        }
    }

    fn empty_args() -> PlayArgs {
        PlayArgs {
            file: None,
            midi_ports: Vec::new(),
            bpm: None,
            list_devices: false,
            device_json: false,
            audio_profile: None,
            project_specification: None,
            project_lock: None,
            audio_device: None,
            audio_rate: None,
            audio_buffer: None,
            audio_format: None,
            audio_channels: None,
            audio_roles: Vec::new(),
            audio_input: false,
            no_audio_input: false,
            audio_input_device: None,
            audio_input_rate: None,
            audio_input_buffer: None,
            audio_input_format: None,
            audio_input_channels: None,
            audio_input_roles: Vec::new(),
            no_synth: false,
            r#loop: false,
            no_loop: false,
            scene: None,
            render_to: None,
            stem_directory: None,
            render_seconds: None,
            project: None,
            click: false,
            no_click: false,
            count_in: None,
            midi_in: Vec::new(),
            midi_route: Vec::new(),
            midi_clock_master: None,
            midi_clock_slave: None,
        }
    }

    #[test]
    fn audio_overrides_preserve_absent_fields_and_parse_persistent_identities() {
        let mut args = empty_args();
        args.audio_device = Some("coreaudio:uid:with:colons".to_owned());
        args.audio_rate = Some(96_000);
        args.audio_roles = vec!["0=front_left".to_owned(), "1=front_right".to_owned()];
        args.audio_input = true;
        args.audio_input_format = Some("i16".to_owned());
        let overrides = parse_audio_overrides(&args).unwrap();
        assert_eq!(
            overrides.output.device,
            Some(neume_rt::AudioDeviceIdentity {
                backend: "coreaudio".to_owned(),
                backend_device_id: "uid:with:colons".to_owned(),
            })
        );
        assert_eq!(overrides.output.sample_rate_hz, Some(96_000));
        assert_eq!(overrides.output.buffer_frames, None);
        assert_eq!(overrides.output.roles.as_ref().unwrap().len(), 2);
        assert_eq!(overrides.input_enabled, Some(true));
        assert_eq!(
            overrides.input.sample_format,
            Some(neume_rt::AudioSampleFormat::I16)
        );
        assert_eq!(overrides.fallback, None);
    }

    #[test]
    fn malformed_audio_override_is_a_usage_error() {
        let mut args = empty_args();
        args.audio_device = Some("display name only".to_owned());
        assert!(matches!(
            parse_audio_overrides(&args),
            Err(CliError::Usage(message)) if message.contains("BACKEND:BACKEND_DEVICE_ID")
        ));
    }

    fn session_with_scenes(scene_names: &[&str]) -> Session {
        let mut s = Session::new("test");
        for name in scene_names {
            s.add_scene(name);
        }
        let track = Track::midi("v", s.scene_count());
        s.add_track(track);
        s
    }

    fn session_with_arrangement() -> Session {
        let mut s = Session::new("test");
        s.add_scene("arr0");
        s.add_track(Track::midi("v", s.scene_count()));
        s.arrangement.push(ArrangementSection {
            name: "A".into(),
            start_bar: 0,
            end_bar: 4,
            scene_index: 0,
            strategy: String::new(),
            scene_tag: String::new(),
            intensity: None,
            click: None,
        });
        s
    }

    #[test]
    fn canonical_render_flags_parse() {
        let canonical = Cli::try_parse_from([
            "neume",
            "play",
            "song.neu",
            "--output",
            "out.wav",
            "--seconds",
            "8",
        ])
        .unwrap();
        let Some(Command::Play(canonical)) = canonical.command else {
            panic!("expected play commands");
        };
        assert_eq!(canonical.render_to, Some(PathBuf::from("out.wav")));
        assert_eq!(canonical.render_seconds, Some(8.0));
    }

    #[test]
    fn audio_device_json_flag_requires_and_accepts_listing_mode() {
        let parsed = Cli::try_parse_from(["neume", "play", "--list-devices", "--json"]).unwrap();
        let Some(Command::Play(args)) = parsed.command else {
            panic!("expected play command");
        };
        assert!(args.list_devices);
        assert!(args.device_json);

        assert!(Cli::try_parse_from(["neume", "play", "song.neu", "--json"]).is_err());
    }

    #[test]
    fn audio_catalog_human_and_json_render_the_same_descriptor() {
        let catalog = audio_catalog_fixture();
        let human = render_audio_catalog_human(&catalog);
        for expected in [
            "Studio Interface [coreaudio / duplex]",
            "catalog id: coreaudio:fixture-id",
            "backend device id: coreaudio:fixture-id",
            "identity: backend-reported persistent",
            "output: 8 ch, f32, 44100..=96000 Hz, buffer 64..=1024 frames",
        ] {
            assert!(
                human.contains(expected),
                "missing `{expected}` in:\n{human}"
            );
        }

        let json = render_audio_catalog_json(&catalog).unwrap();
        let decoded: neume_rt::AudioDeviceCatalog = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, catalog);
    }

    #[test]
    fn recovery_probe_statuses_are_textual_stable_and_exact_only() {
        let absent = neume_rt::AudioRecoveryProbe::DeviceAbsent {
            endpoints: vec![
                neume_rt::MissingAudioEndpoint {
                    direction: neume_rt::AudioDirection::Output,
                    backend: "fixture output".to_owned(),
                    backend_device_id: "main:1".to_owned(),
                },
                neume_rt::MissingAudioEndpoint {
                    direction: neume_rt::AudioDirection::Input,
                    backend: "fixture input".to_owned(),
                    backend_device_id: "capture:2".to_owned(),
                },
            ],
            available_replacements: 2,
        };
        let changed = neume_rt::AudioRecoveryProbe::ConfigurationChanged {
            diagnostic: "sample rate changed".to_owned(),
        };
        let exact = neume_rt::AudioRecoveryProbe::ExactReopenReady;
        let absent_projection = project_audio_recovery_probe(&absent);
        let absent_status = &absent_projection.message;
        for expected in [
            "action=wait",
            "direction=output backend=\"fixture output\" backend_device_id=\"main:1\"",
            "direction=input backend=\"fixture input\" backend_device_id=\"capture:2\"",
            "available_replacements=2",
        ] {
            assert!(
                absent_status.contains(expected),
                "missing {expected} in {absent_status}"
            );
        }
        assert!(audio_recovery_probe_status(&changed).contains("action=blocked"));
        assert!(
            audio_recovery_probe_status(&changed).contains("diagnostic=\"sample rate changed\"")
        );
        assert!(audio_recovery_probe_status(&exact).contains("action=recover_exact"));
        assert!(absent_projection.warning);
        assert!(project_audio_recovery_probe(&changed).warning);
        assert!(!project_audio_recovery_probe(&exact).warning);
        let absent_details = absent_projection.details;
        assert_eq!(absent_details["phase"], "probe");
        assert_eq!(absent_details["action"], "wait");
        assert_eq!(absent_details["probe"]["status"], "device_absent");
        assert_eq!(
            absent_details["probe"]["endpoints"][0],
            json!({
                "direction": "output",
                "backend": "fixture output",
                "backend_device_id": "main:1",
            })
        );
        assert_eq!(
            absent_details["probe"]["endpoints"][1],
            json!({
                "direction": "input",
                "backend": "fixture input",
                "backend_device_id": "capture:2",
            })
        );
        assert_eq!(audio_recovery_probe_details(&changed)["action"], "blocked");
        assert_eq!(
            audio_recovery_probe_details(&exact)["action"],
            "recover_exact"
        );
        let now = Instant::now();
        assert!(!should_attempt_exact_recovery(Some(&absent), None, now));
        assert!(!should_attempt_exact_recovery(Some(&changed), None, now));
        assert!(should_attempt_exact_recovery(Some(&exact), None, now));
    }

    #[test]
    fn recovery_report_status_retains_gap_and_discard_evidence() {
        let status = audio_recovery_report_fields_status(2_500_000, false, true, true, 3, 4, true);
        for expected in [
            "status=recovered",
            "gap_ns=2500000",
            "configuration=exact",
            "transport_resumed=true",
            "transport_and_session_revision_preserved=true",
            "stale_commands_discarded_before_report=3",
            "stale_input_events_discarded_before_report=4",
            "notes_silenced=true",
        ] {
            assert!(status.contains(expected), "missing {expected} in {status}");
        }
    }

    #[test]
    fn recovery_report_and_failure_details_remain_structured() {
        let serialized_report = json!({
            "incident": { "id": 7, "kind": "output_stream_failed" },
            "gap_ns": 2_500_000,
            "stale_commands_discarded_before_report": 3,
            "stale_input_events_discarded_before_report": 4,
        });
        let report_details = audio_recovery_report_details_from_value(&serialized_report);
        assert_eq!(report_details["phase"], "complete");
        assert_eq!(report_details["action"], "recovered");
        assert_eq!(report_details["report"], serialized_report);

        let failure = audio_recovery_failure_details("replacement callback timed out");
        assert_eq!(failure["phase"], "recover_exact");
        assert_eq!(failure["action"], "wait");
        assert_eq!(failure["error"], "replacement callback timed out");
    }

    #[test]
    fn render_meter_length_accounts_for_the_beat_unit() {
        assert!((quarter_notes_per_bar(Some((4, 4))) - 4.0).abs() < f64::EPSILON);
        assert!((quarter_notes_per_bar(Some((16, 16))) - 4.0).abs() < f64::EPSILON);
        assert!((quarter_notes_per_bar(Some((9, 8))) - 4.5).abs() < f64::EPSILON);
        assert!((quarter_notes_per_bar(Some((16, 4))) - 16.0).abs() < f64::EPSILON);
        assert!((quarter_notes_per_bar(None) - 4.0).abs() < f64::EPSILON);
    }

    #[test]
    fn midi_input_channel_is_checked_against_one_based_midi_range() {
        for channel in [1, 16] {
            let parsed = parse_midi_input_spec(&format!("keys=Port@{channel}")).unwrap();
            assert_eq!(parsed.2, Some(channel));
        }
        for channel in [0, 20] {
            let error = parse_midi_input_spec(&format!("keys=Port@{channel}")).unwrap_err();
            let CliError::Usage(message) = error else {
                panic!("expected usage error");
            };
            assert!(message.contains(&channel.to_string()));
            assert!(message.contains("1-16"));
        }
    }

    #[test]
    fn invalid_midi_input_is_rejected_before_source_io() {
        let mut args = empty_args();
        args.file = Some(PathBuf::from("definitely-missing.neu"));
        args.midi_in.push("keys=Port@20".to_owned());

        let error = run(&args).unwrap_err();
        assert!(matches!(error, CliError::Usage(message) if message.contains("20")));
    }

    #[test]
    fn resolve_mode_arrangement_default_is_arrangement() {
        let s = session_with_arrangement();
        let args = empty_args();
        assert_eq!(resolve_mode(&s, &args).unwrap(), AuditionMode::Arrangement);
    }

    #[test]
    fn resolve_mode_arrangement_with_loop_flag_loops() {
        let s = session_with_arrangement();
        let mut args = empty_args();
        args.r#loop = true;
        assert_eq!(
            resolve_mode(&s, &args).unwrap(),
            AuditionMode::ArrangementLoop,
        );
    }

    #[test]
    fn resolve_mode_session_default_is_scene_loop_first_scene() {
        let s = session_with_scenes(&["a", "b"]);
        let args = empty_args();
        assert_eq!(
            resolve_mode(&s, &args).unwrap(),
            AuditionMode::SceneLoop { scene_index: 0 },
        );
    }

    #[test]
    fn offline_scene_mode_is_launched_at_tick_zero() {
        let mut session = session_with_scenes(&["default"]);
        let mut options = RuntimeOptions {
            auto_start_arrangement: false,
            ..RuntimeOptions::default()
        };
        prepare_offline_launch(
            &mut session,
            &mut options,
            AuditionMode::SceneLoop { scene_index: 0 },
        );
        assert!(options.auto_start_arrangement);
        assert!(!options.loop_arrangement);
        assert_eq!(session.arrangement.len(), 1);
        assert_eq!(session.arrangement[0].start_bar, 0);
        assert_eq!(session.arrangement[0].scene_index, 0);
    }

    #[test]
    fn resolve_mode_session_with_no_loop_becomes_scene_once() {
        let s = session_with_scenes(&["a"]);
        let mut args = empty_args();
        args.no_loop = true;
        assert_eq!(
            resolve_mode(&s, &args).unwrap(),
            AuditionMode::SceneOnce { scene_index: 0 },
        );
    }

    #[test]
    fn resolve_mode_named_scene_resolves_to_its_index() {
        let s = session_with_scenes(&["intro", "verse", "chorus"]);
        let mut args = empty_args();
        args.scene = Some("verse".to_owned());
        assert_eq!(
            resolve_mode(&s, &args).unwrap(),
            AuditionMode::SceneLoop { scene_index: 1 },
        );
    }

    #[test]
    fn resolve_mode_numeric_scene_index_resolves() {
        let s = session_with_scenes(&["a", "b", "c"]);
        let mut args = empty_args();
        args.scene = Some("2".to_owned());
        assert_eq!(
            resolve_mode(&s, &args).unwrap(),
            AuditionMode::SceneLoop { scene_index: 2 },
        );
    }

    #[test]
    fn resolve_mode_missing_named_scene_errors() {
        let s = session_with_scenes(&["a", "b"]);
        let mut args = empty_args();
        args.scene = Some("ghost".to_owned());
        let err = resolve_mode(&s, &args).expect_err("missing scene errors");
        let msg = err.to_string();
        assert!(msg.contains("ghost"), "{msg}");
        assert!(msg.contains("no scene named"), "{msg}");
    }

    #[test]
    fn resolve_mode_numeric_out_of_range_errors() {
        let s = session_with_scenes(&["a"]);
        let mut args = empty_args();
        args.scene = Some("9".to_owned());
        let err = resolve_mode(&s, &args).expect_err("out-of-range errors");
        let msg = err.to_string();
        assert!(msg.contains("out of range"), "{msg}");
    }

    #[test]
    fn resolve_mode_empty_session_errors() {
        let s = Session::new("test");
        let args = empty_args();
        let err = resolve_mode(&s, &args).expect_err("empty session errors");
        let msg = err.to_string();
        assert!(msg.contains("no arrangement and no scenes"), "{msg}");
    }

    #[test]
    fn describe_mode_returns_documented_strings() {
        assert_eq!(
            describe_mode(AuditionMode::Arrangement),
            "arrangement (plays once, then transport idles)",
        );
        assert_eq!(
            describe_mode(AuditionMode::ArrangementLoop),
            "arrangement (loops once after the first pass)",
        );
        assert_eq!(
            describe_mode(AuditionMode::SceneLoop { scene_index: 0 }),
            "scene loop",
        );
        assert_eq!(
            describe_mode(AuditionMode::SceneOnce { scene_index: 0 }),
            "scene one-shot",
        );
    }

    /// Build a single-track, single-scene session whose lone clip
    /// is the given variant. The caller picks `is_loop` to know
    /// what `apply_loop_override` should produce.
    fn single_clip_session(clip: Clip) -> Session {
        let mut s = Session::new("t");
        s.scenes.push(Scene { name: "s".into() });
        let mut track = Track::midi("v", 1);
        track.clip_slots[0] = Some(clip);
        s.tracks.push(track);
        s
    }

    #[test]
    fn apply_loop_override_midi_scene_loop_sets_loop_ticks() {
        let pattern = Pattern::from_events(
            [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
            "v",
        );
        let mut s = single_clip_session(Clip::Midi {
            name: "v".into(),
            pattern,
            loop_ticks: None,
        });
        apply_loop_override(&mut s, AuditionMode::SceneLoop { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Midi { loop_ticks, .. }) => assert!(loop_ticks.is_some()),
            other => panic!("expected MIDI clip, got {other:?}"),
        }
    }

    #[test]
    fn apply_loop_override_midi_scene_once_clears_loop_ticks() {
        let pattern = Pattern::from_events(
            [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
            "v",
        );
        let mut s = single_clip_session(Clip::Midi {
            name: "v".into(),
            pattern,
            loop_ticks: Some(1920),
        });
        apply_loop_override(&mut s, AuditionMode::SceneOnce { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Midi { loop_ticks, .. }) => assert_eq!(*loop_ticks, None),
            other => panic!("expected MIDI clip, got {other:?}"),
        }
    }

    #[test]
    fn apply_loop_override_audio_flips_looping_flag() {
        let mut s = single_clip_session(Clip::Audio {
            name: "a".into(),
            samples: vec![0.0; 32],
            channels: 1,
            sample_rate: 48_000,
            warp: false,
            looping: false,
            path: None,
        });
        apply_loop_override(&mut s, AuditionMode::SceneLoop { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Audio { looping, .. }) => assert!(*looping),
            other => panic!("expected Audio clip, got {other:?}"),
        }
        apply_loop_override(&mut s, AuditionMode::SceneOnce { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Audio { looping, .. }) => assert!(!*looping),
            other => panic!("expected Audio clip, got {other:?}"),
        }
    }

    #[test]
    fn apply_loop_override_automation_sets_and_clears_loop_ticks() {
        let mut s = single_clip_session(Clip::Automation {
            name: "auto".into(),
            channel: 0,
            cc: 74,
            points: vec![(0, 0), (480, 127)],
            span_ticks: 1920,
            loop_ticks: None,
        });
        apply_loop_override(&mut s, AuditionMode::SceneLoop { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Automation {
                loop_ticks,
                span_ticks,
                ..
            }) => {
                assert_eq!(*loop_ticks, Some(*span_ticks));
            }
            other => panic!("expected Automation clip, got {other:?}"),
        }
        apply_loop_override(&mut s, AuditionMode::SceneOnce { scene_index: 0 });
        match &s.tracks[0].clip_slots[0] {
            Some(Clip::Automation { loop_ticks, .. }) => assert_eq!(*loop_ticks, None),
            other => panic!("expected Automation clip, got {other:?}"),
        }
    }

    #[test]
    fn apply_loop_override_arrangement_mode_is_noop() {
        let pattern = Pattern::from_events(
            [neume_core::MidiEvent::new(0, 240, 60, 100, 0).unwrap()],
            "v",
        );
        let mut s = single_clip_session(Clip::Midi {
            name: "v".into(),
            pattern,
            loop_ticks: Some(1920),
        });
        let before = s.clone();
        apply_loop_override(&mut s, AuditionMode::Arrangement);
        assert_eq!(s, before);
        apply_loop_override(&mut s, AuditionMode::ArrangementLoop);
        assert_eq!(s, before);
    }
}
