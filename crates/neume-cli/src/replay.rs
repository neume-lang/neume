//! `neume replay PERF --source FILE -o OUT.mid`: replay a recorded
//! performance headlessly, write its deterministic MIDI rendering, and
//! print the applied-command transcript.

use std::path::PathBuf;

use clap::Args;

use crate::CliError;

/// Arguments for `neume replay`.
#[derive(Args, Debug)]
pub struct ReplayArgs {
    /// Recorded `.neume-perf` performance log.
    pub performance: PathBuf,

    /// Original `.neu` source used to create the performance.
    #[arg(long)]
    pub source: PathBuf,

    /// Destination MIDI file.
    #[arg(short = 'o', long = "output")]
    pub output: PathBuf,
}

/// Replay a performance log and write its deterministic MIDI rendering.
pub fn run(args: &ReplayArgs) -> Result<(), CliError> {
    let log = neume_live::PerformanceLog::load(&args.performance)
        .map_err(|err| map_perf_log_err(&err))?;
    let source = std::fs::read_to_string(&args.source)?;
    let replay =
        neume_live::perf_log::replay_with_scheduler(&log, &source, neume_standard::schedule)
            .map_err(|err| map_perf_log_err(&err))?;
    replay
        .write_midi(&args.output)
        .map_err(|err| map_perf_log_err(&err))?;

    for line in replay.transcript() {
        println!("{line}");
    }
    if let Some(revision) = replay.active_revision() {
        println!("active revision {revision}");
    }
    println!(
        "replayed {} revision(s), {} adapter(s)",
        replay.revisions().len(),
        replay.adapters().len()
    );
    Ok(())
}

fn map_perf_log_err(err: &neume_live::PerfLogError) -> CliError {
    CliError::Runtime(err.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::Parser;

    use crate::{Cli, Command};

    #[test]
    fn replay_arguments_parse_short_output_flag() {
        let cli = Cli::try_parse_from([
            "neume",
            "replay",
            "set.neume-perf",
            "--source",
            "song.neu",
            "-o",
            "render.mid",
        ])
        .unwrap();

        let Some(Command::Replay(args)) = cli.command else {
            panic!("expected replay command");
        };
        assert_eq!(args.performance, PathBuf::from("set.neume-perf"));
        assert_eq!(args.source, PathBuf::from("song.neu"));
        assert_eq!(args.output, PathBuf::from("render.mid"));
    }

    #[test]
    fn replay_requires_source_and_output() {
        let err = Cli::try_parse_from(["neume", "replay", "set.neume-perf"]).unwrap_err();
        let rendered = err.to_string();
        assert!(rendered.contains("--source"), "{rendered}");
        assert!(rendered.contains("--output"), "{rendered}");
    }
}
