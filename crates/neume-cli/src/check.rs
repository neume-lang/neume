//! `neume check FILE.neu` multi-voice constraint diagnostics.

use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Args;
use neume_constraint::{Violation, ViolationKind};

use crate::CliError;

/// Arguments for checking a scheduled composition.
#[derive(Args, Debug)]
pub struct CheckArgs {
    /// Path to a `.neu` source file.
    pub file: PathBuf,
    /// Named rule set from the neume-genres registry.
    #[arg(long, default_value = "fux_species")]
    pub rules: String,
    /// Emit the complete result as one versioned JSON document.
    #[arg(long)]
    pub json: bool,
    /// Check structural definitions and show draft hole goals without preparing audio.
    #[arg(long, conflicts_with = "rules")]
    pub types: bool,
}

/// Schedule a source file and report stable, ordered violations.
pub fn run(args: &CheckArgs) -> Result<(), CliError> {
    let loaded = crate::source::load_program(&args.file)?;
    if args.types {
        return check_types(&loaded, args.json);
    }
    let schedule = crate::source::render_schedule(&loaded.program, &loaded.source, &loaded.path)?;
    let rule_set = neume_genres::rule_set(&args.rules).ok_or_else(|| {
        CliError::Usage(format!(
            "unknown rule set `{}`; available: {}",
            args.rules,
            neume_genres::list_rule_sets().join(", ")
        ))
    })?;
    let violations = rule_set.check(&schedule.voices);
    if args.json {
        println!(
            "{}",
            report_json(rule_set.name.as_str(), schedule.voices.len(), &violations)
        );
    } else {
        print!(
            "{}",
            report(rule_set.name.as_str(), schedule.voices.len(), &violations)
        );
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(CliError::SilentExit(1))
    }
}

fn check_types(loaded: &crate::source::Loaded, json: bool) -> Result<(), CliError> {
    let app = neume_standard::standard().map_err(|error| CliError::Runtime(error.to_string()))?;
    let expanded = app.elaborate(&loaded.program).map_err(|diagnostics| {
        let error = neume_dsl::ScheduleError::Elaboration {
            summary: diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
            diagnostics,
        };
        crate::source::emit_diagnostic(&neume_dsl::diagnostic::Diagnostic::from_schedule_error(
            &error,
            Some(&loaded.program),
            &loaded.source,
            &loaded.path,
        ));
        CliError::Schedule(error)
    })?;
    if json {
        let mut report = serde_json::json!({
            "schema_version": 1,
            "status": if expanded.holes.is_empty() { "clean" } else { "draft" },
            "holes": expanded.holes,
        });
        if !expanded.law_checks.is_empty() {
            report["law_checks"] = serde_json::json!(expanded.law_checks);
        }
        if !expanded.lens_checks.is_empty() {
            report["lens_checks"] = serde_json::json!(expanded.lens_checks);
        }
        println!("{report}");
    } else if expanded.holes.is_empty() {
        println!("{}: structural types checked", loaded.path);
        for check in &expanded.lens_checks {
            println!("  lens {} passed ({} comparisons)", check.lens, check.cases);
        }
        for check in &expanded.law_checks {
            println!(
                "  {} using {} passed ({} cases)",
                check.law, check.handler, check.cases
            );
        }
    } else {
        for goal in &expanded.holes {
            let prefix = loaded
                .source
                .get(..goal.span.start as usize)
                .unwrap_or_default();
            let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
            let column = prefix
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count()
                + 1;
            println!("{}:{line}:{column}: {goal}", loaded.path);
        }
    }
    Ok(())
}

/// Render the complete checker result as one stable, versioned JSON document.
#[must_use]
pub fn report_json(
    rule_set: &str,
    voice_count: usize,
    violations: &[Violation],
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "status": if violations.is_empty() { "clean" } else { "failed" },
        "rule_set": rule_set,
        "voice_count": voice_count,
        "violation_count": violations.len(),
        "violations": violations.iter().map(|violation| serde_json::json!({
            "tick": violation.tick,
            "voices": violation.voices.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "rule_index": violation.rule_index,
            "kind": kind_label(&violation.kind),
        })).collect::<Vec<_>>(),
    })
}

/// Render checker output independently of terminal I/O.
#[must_use]
pub fn report(rule_set: &str, voice_count: usize, violations: &[Violation]) -> String {
    let mut output = String::new();
    if violations.is_empty() {
        let _ = writeln!(
            output,
            "check: clean rules={rule_set} voices={voice_count} violations=0"
        );
        return output;
    }

    let _ = writeln!(
        output,
        "check: failed rules={rule_set} voices={voice_count} violations={}",
        violations.len()
    );
    for violation in violations {
        let voices = violation
            .voices
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let _ = writeln!(
            output,
            "violation tick={} voices={} rule={} kind={}",
            violation.tick,
            voices,
            violation.rule_index,
            kind_label(&violation.kind)
        );
    }
    output
}

fn kind_label(kind: &ViolationKind) -> String {
    match kind {
        ViolationKind::Parallel {
            interval_pc,
            motion,
        } => format!("parallel(interval_pc={interval_pc},motion={motion:?})").to_lowercase(),
        ViolationKind::Hidden {
            interval_pc,
            motion,
        } => format!("hidden(interval_pc={interval_pc},motion={motion:?})").to_lowercase(),
        ViolationKind::Leap {
            semitones,
            resolution_required,
        } => format!("leap(semitones={semitones},resolution_required={resolution_required})"),
        ViolationKind::Range { pitch, lo, hi } => {
            format!("range(pitch={pitch},lo={lo},hi={hi})")
        }
        ViolationKind::Spacing { semitones, max } => {
            format!("spacing(semitones={semitones},max={max})")
        }
        ViolationKind::Displacement {
            distance,
            bound,
            metric,
        } => format!(
            "displacement(distance={distance:.3},bound={bound:.3},metric={:?})",
            metric.kind
        )
        .to_lowercase(),
        ViolationKind::Crossing => "crossing".to_owned(),
        ViolationKind::SimultaneousOnsets => "simultaneous_onsets".to_owned(),
        ViolationKind::UnpreparedDissonance {
            interval_pc,
            window,
        } => format!("unprepared_dissonance(interval_pc={interval_pc},window={window})"),
    }
}

#[cfg(test)]
mod tests {
    use neume_constraint::{Violation, ViolationKind, VoiceId};

    use super::*;

    #[test]
    fn report_is_stable_for_clean_and_failing_results() {
        assert_eq!(
            report("fux_species", 2, &[]),
            "check: clean rules=fux_species voices=2 violations=0\n"
        );
        let violation = Violation {
            rule_set: "fux_species".to_owned(),
            rule_index: 0,
            tick: 480,
            voices: vec![VoiceId::from("lower"), VoiceId::from("upper")],
            kind: ViolationKind::Parallel {
                interval_pc: 7,
                motion: neume_constraint::classify_motion((48, 55), (50, 57)),
            },
        };
        assert_eq!(
            report("fux_species", 2, &[violation]),
            "check: failed rules=fux_species voices=2 violations=1\n\
             violation tick=480 voices=lower,upper rule=0 kind=parallel(interval_pc=7,motion=parallel)\n"
        );
    }

    #[test]
    fn json_report_retains_machine_readable_violation_fields() {
        let violation = Violation {
            rule_set: "fux_species".to_owned(),
            rule_index: 2,
            tick: 960,
            voices: vec![VoiceId::from("tenor"), VoiceId::from("alto")],
            kind: ViolationKind::Crossing,
        };
        let value = report_json("fux_species", 4, &[violation]);
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["status"], "failed");
        assert_eq!(value["voice_count"], 4);
        assert_eq!(value["violations"][0]["voices"][0], "tenor");
        assert_eq!(value["violations"][0]["kind"], "crossing");
    }
}
