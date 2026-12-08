//! `neume parse FILE.neu` and `neume unparse FILE.neu` subcommands.

use std::path::PathBuf;

use clap::Args;

use crate::CliError;

/// `neume parse FILE.neu` arguments.
#[derive(Args, Debug)]
pub struct ParseArgs {
    /// Path to a `.neu` source file.
    pub file: PathBuf,
    /// Print the walked AST as JSON instead of a one-line summary.
    #[arg(long = "json")]
    pub json: bool,
}

/// Parse `args.file` and either summarise it or dump the walked AST.
/// Parse / schedule failures are rendered as Rust-style diagnostics
/// with row, column, source snippet, and "did you mean …?" hints.
pub fn run(args: &ParseArgs) -> Result<(), CliError> {
    // Load through the shared helper so `import` statements resolve
    // against the file's directory before the summary and schedule
    // pass see the program. A parse failure renders the same
    // Rust-style diagnostic to stderr and returns `ParseFailure`; an
    // unresolvable import returns a typed `ImportResolution` error.
    let loaded = crate::source::load_program(&args.file)?;
    let source = loaded.source;
    let path_str = loaded.path;
    let prog = loaded.program;
    if args.json {
        let json = serde_json::to_string_pretty(&prog)?;
        println!("{json}");
        return Ok(());
    }
    println!(
        "{}: parsed {} byte(s); {} statement(s)",
        args.file.display(),
        source.len(),
        prog.statements.len()
    );
    // The schedule pass lives here, outside the pure summary renderer,
    // so a program that parses but cannot be scheduled renders its
    // diagnostic to stderr and returns a non-zero error. The structural
    // counts (always available from the AST) print to stdout either way.
    let sched = neume_standard::schedule(&prog);
    print!("{}", summary_to_string(&prog, sched.as_ref().ok()));
    if let Err(e) = sched {
        let diag = neume_dsl::diagnostic::Diagnostic::from_schedule_error(
            &e,
            Some(&prog),
            &source,
            &path_str,
        );
        crate::source::emit_diagnostic(&diag);
        return Err(CliError::Schedule(e));
    }
    Ok(())
}

/// Render the per-feature summary to a `String`. Pure (no I/O) so
/// unit tests can snapshot the exact bytes produced for a fixture.
///
/// The structural counts come from the AST and always render. The
/// schedule-derived sections (metadata, theory annotations, automation
/// and LFO plans, the cue table) render only when a scheduled program
/// is supplied; a schedule failure is reported by the caller as a
/// diagnostic on stderr and never appears in this string.
fn summary_to_string(prog: &neume_dsl::Program, sched: Option<&neume_dsl::Schedule>) -> String {
    let mut out = String::new();
    write_summary(&mut out, prog, sched);
    out
}

fn write_summary(out: &mut String, prog: &neume_dsl::Program, sched: Option<&neume_dsl::Schedule>) {
    use neume_dsl::Stmt;
    use std::fmt::Write as _;

    macro_rules! wln {
        ($($arg:tt)*) => {{ let _ = writeln!(out, $($arg)*); }};
    }

    // Structural counts from the raw AST (always available, even when
    // the schedule fails).
    let mut directives = 0;
    let mut constraints = 0;
    let mut macros_n = 0;
    let mut modules = 0;
    let mut imports = 0;
    let mut exports = 0;
    let mut buses = 0;
    let mut voices = 0;
    let mut sections = 0;
    let mut loops = 0;
    let mut transforms_short = 0;
    let mut transforms_long = 0;
    let mut cue_decls = 0;
    let mut on_cue_decls = 0;
    let mut mod_decls = 0;
    for s in &prog.statements {
        match s {
            Stmt::Directive { .. } => directives += 1,
            Stmt::ConstraintDecl { .. } => constraints += 1,
            Stmt::MacroDecl { .. } | Stmt::PerformanceMacroDecl { .. } => macros_n += 1,
            Stmt::ModuleDecl { .. } => modules += 1,
            Stmt::ImportDecl { .. } => imports += 1,
            Stmt::ExportDecl { .. } => exports += 1,
            Stmt::BusDecl { .. } | Stmt::InstrumentDecl { .. } => buses += 1,
            Stmt::VoiceDecl { .. } => voices += 1,
            Stmt::InlineVoiceDecl { .. } => {
                buses += 1;
                voices += 1;
            }
            Stmt::RoleVoicesDecl { bindings, .. } => voices += bindings.len(),
            Stmt::SectionDecl { .. } => sections += 1,
            Stmt::LoopDecl { .. } => loops += 1,
            Stmt::TransformDecl {
                body: neume_dsl::ast::TransformBody::Short { .. },
                ..
            } => transforms_short += 1,
            Stmt::TransformDecl {
                body: neume_dsl::ast::TransformBody::Long { .. },
                ..
            } => transforms_long += 1,
            Stmt::CueDecl { .. } => cue_decls += 1,
            Stmt::OnCueDecl { .. } => on_cue_decls += 1,
            Stmt::ModDecl { .. } => mod_decls += 1,
            _ => {}
        }
    }
    wln!("  declarations:");
    wln!("    directives        {directives}");
    wln!("    buses             {buses}");
    wln!("    voices            {voices}");
    wln!("    sections          {sections}  loops {loops}");
    wln!("    transforms            {transforms_short} short  {transforms_long} long");
    wln!("    cues              {cue_decls} triggers, {on_cue_decls} handlers");
    wln!("    modulations       {mod_decls}");
    wln!("    constraints       {constraints}");
    wln!("    macros            {macros_n}");
    wln!("    modules           {modules}");
    wln!("    import/export     {imports} import, {exports} export");

    // Schedule-evaluated counts (metadata, theory overrides,
    // automation plans, modulation plans, pre-evaluated cues). Present
    // only when the caller scheduled the program successfully.
    if let Some(sched) = sched {
        if !sched.title.is_empty() || !sched.composer.is_empty() || !sched.album.is_empty() {
            wln!("  metadata:");
            if !sched.title.is_empty() {
                wln!("    title             {}", sched.title);
            }
            if !sched.composer.is_empty() {
                wln!("    composer          {}", sched.composer);
            }
            if !sched.album.is_empty() {
                wln!("    album             {}", sched.album);
            }
        }
        if !sched.key.is_empty() || !sched.scale.is_empty() || !sched.root.is_empty() {
            wln!("  theory annotations:");
            if !sched.key.is_empty() {
                wln!("    @key              {}", sched.key);
            }
            if !sched.scale.is_empty() {
                wln!("    @scale            {}", sched.scale);
            }
            if !sched.root.is_empty() {
                wln!("    @root             {}", sched.root);
            }
        }
        let theory_overrides: Vec<&neume_dsl::SectionPlan> = sched
            .sections
            .iter()
            .filter(|p| p.theory_override.is_some())
            .collect();
        if !theory_overrides.is_empty() {
            wln!("  section theory overrides:");
            for p in theory_overrides {
                if let Some((axis, recipe)) = &p.theory_override {
                    wln!("    '{}'  {axis} -> {recipe}", p.name);
                }
            }
        }
        if !sched.automations.is_empty() {
            wln!("  automation plans:");
            for (name, plan) in &sched.automations {
                wln!(
                    "    {name:16}  curve={} from {} to {} span_ticks={} cc={}",
                    plan.curve,
                    plan.from,
                    plan.to,
                    plan.span_ticks,
                    plan.cc
                );
            }
        }
        if !sched.modulations.is_empty() {
            wln!("  LFO modulations:");
            for (name, plan) in &sched.modulations {
                wln!(
                    "    {name:16}  shape={} freq={}Hz depth={} cc={} ch={}",
                    plan.shape,
                    plan.freq_hz,
                    plan.depth,
                    plan.cc,
                    plan.channel
                );
            }
        }
        if !sched.cues.is_empty() || !sched.cue_triggers.is_empty() {
            wln!("  cue table:");
            for name in sched.cues.keys() {
                let has_trigger = sched.cue_triggers.contains_key(name);
                let arrow = if has_trigger { "auto" } else { "manual" };
                wln!("    '{name}'  ({arrow})");
            }
            for name in sched.cue_triggers.keys() {
                if !sched.cues.contains_key(name) {
                    wln!("    '{name}'  (trigger only, no handler)");
                }
            }
        }
    }
}

/// `neume unparse FILE.neu` arguments.
#[derive(Args, Debug)]
pub struct UnparseArgs {
    /// Path to a `.neu` source file.
    pub file: PathBuf,
}

/// Parse a `.neu` file then emit canonical source.
pub fn run_unparse(args: &UnparseArgs) -> Result<(), CliError> {
    let loaded = crate::source::read_and_parse(&args.file)?;
    print!("{}", neume_dsl::unparse(&loaded.program));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A small fixture that exercises every summary section:
    // declarations (directives, buses, voices, sections, cues,
    // mods, constraints), metadata (@title/@composer/@album),
    // theory annotations (@key/@scale/@root), section theory
    // overrides, automation plans, modulation plans, and the cue
    // table (both a `cue` trigger and an `on cue` handler).
    const FULL_FIXTURE: &str = concat!(
        "@bpm 120\n",
        "@title 'Test Piece'\n",
        "@composer 'Tester'\n",
        "@album 'Anthology'\n",
        "@key 'C major'\n",
        "@scale 'major'\n",
        "@root 'C'\n",
        "bus drums : midi 'Drum Bus'\n",
        "voice kick on drums = \"bd ~ bd ~\"\n",
        "voice cutoff on drums = automate :linear from 0 to 127 over 4 bars\n",
        "mod wobble = lfo shape=sine freq=1.0 depth=0.5 cc=74 channel=0\n",
        "constraint never_eq(a, b) = a != b\n",
        "section 'A' bars 0..4 voices [kick] theory rhythm : adi_tala\n",
        "cue 'verse' = \"60\"\n",
        "on cue 'verse' : \"62\"\n",
    );

    #[test]
    fn summary_covers_every_section_for_full_fixture() {
        let prog = neume_dsl::parse(FULL_FIXTURE).expect("fixture parses");
        let sched = neume_dsl::schedule(&prog).expect("fixture schedules");
        let s = summary_to_string(&prog, Some(&sched));
        // Structural counts.
        assert!(s.contains("  declarations:"), "{s}");
        assert!(s.contains("buses             1"), "{s}");
        assert!(s.contains("voices            2"), "{s}");
        assert!(s.contains("sections          1"), "{s}");
        assert!(s.contains("modulations       1"), "{s}");
        assert!(s.contains("constraints       1"), "{s}");
        // Metadata.
        assert!(s.contains("  metadata:"), "{s}");
        assert!(s.contains("title             Test Piece"), "{s}");
        assert!(s.contains("composer          Tester"), "{s}");
        assert!(s.contains("album             Anthology"), "{s}");
        // Theory annotations.
        assert!(s.contains("  theory annotations:"), "{s}");
        assert!(s.contains("@key              C major"), "{s}");
        assert!(s.contains("@scale            ionian"), "{s}");
        assert!(s.contains("@root             C"), "{s}");
        // Section theory override.
        assert!(s.contains("  section theory overrides:"), "{s}");
        assert!(s.contains("'A'  rhythm -> adi_tala"), "{s}");
        // Automation plan line.
        assert!(s.contains("  automation plans:"), "{s}");
        assert!(s.contains("cutoff"), "{s}");
        assert!(s.contains("curve=linear"), "{s}");
        // LFO modulation line.
        assert!(s.contains("  LFO modulations:"), "{s}");
        assert!(s.contains("wobble"), "{s}");
        assert!(s.contains("shape=sine"), "{s}");
        // Cue table.
        assert!(s.contains("  cue table:"), "{s}");
        assert!(s.contains("'verse'  (auto)"), "{s}");
    }

    #[test]
    fn summary_is_pure_and_deterministic() {
        let prog = neume_dsl::parse(FULL_FIXTURE).expect("fixture parses");
        let sched = neume_dsl::schedule(&prog).expect("fixture schedules");
        let a = summary_to_string(&prog, Some(&sched));
        let b = summary_to_string(&prog, Some(&sched));
        assert_eq!(a, b);
    }

    #[test]
    fn summary_for_empty_program_emits_only_declarations_block() {
        let prog = neume_dsl::parse("").expect("empty parses");
        let sched = neume_dsl::schedule(&prog).expect("empty schedules");
        let s = summary_to_string(&prog, Some(&sched));
        assert!(s.contains("  declarations:"));
        // No metadata or theory annotations for an empty program.
        assert!(!s.contains("  metadata:"));
        assert!(!s.contains("  theory annotations:"));
        assert!(!s.contains("  automation plans:"));
        assert!(!s.contains("  LFO modulations:"));
        assert!(!s.contains("  cue table:"));
    }

    #[test]
    fn unknown_transform_renders_diagnostic_with_did_you_mean() {
        // `humaize` (typo for `humanize`) triggers E_UNKNOWN_TRANSFORM
        // during schedule. The schedule failure is a distinct error
        // that `parse::run` surfaces to stderr, and its diagnostic
        // carries the "did you mean" hint. The pure summary string,
        // built without a schedule, never contains the error text.
        let source = "voice v on drums = \"60 62\" |> humaize(5)\n";
        let prog = neume_dsl::parse(source).expect("parse");
        let err = neume_dsl::schedule(&prog).expect_err("schedule rejects unknown transform");
        let diag = neume_dsl::diagnostic::Diagnostic::from_schedule_error(
            &err,
            Some(&prog),
            source,
            "scratch",
        );
        let rendered = diag.render();
        assert!(rendered.contains("E_UNKNOWN_TRANSFORM"), "{rendered}");
        assert!(rendered.contains("did you mean `humanize`"), "{rendered}");
        // The structural summary must not leak the schedule diagnostic.
        let s = summary_to_string(&prog, None);
        assert!(!s.contains("E_UNKNOWN_TRANSFORM"), "{s}");
    }
}
