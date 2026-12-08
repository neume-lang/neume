//! Offline source migration for scores and documentation examples.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use clap::Args;
use neume_dsl::migration::{self, MigrationError, Revision};

use crate::CliError;

/// Arguments for the source migration command.
#[derive(Args, Debug)]
pub struct MigrateArgs {
    /// Check the installed grammar chain and report rule changes.
    #[arg(long, conflicts_with_all = ["from", "to", "dry_run", "output", "paths"])]
    pub check: bool,
    /// Grammar revision used to write the input, such as v0.1.0.
    #[arg(long, required_unless_present = "check")]
    pub from: Option<Revision>,
    /// Target grammar revision (defaults to the installed grammar).
    #[arg(long)]
    pub to: Option<Revision>,
    /// Report planned changes and fragments. Write nothing.
    #[arg(long, conflicts_with = "output")]
    pub dry_run: bool,
    /// Write copies to this directory. Existing files are refused.
    #[arg(long, value_name = "DIRECTORY")]
    pub output: Option<PathBuf>,
    /// Score files, Markdown files or directories to process recursively.
    #[arg(value_name = "PATH", required_unless_present = "check")]
    pub paths: Vec<PathBuf>,
}

struct FilePlan {
    path: PathBuf,
    destination: PathBuf,
    before: String,
    after: String,
}

/// Plan and optionally apply one set of source migrations.
pub fn run(args: &MigrateArgs) -> Result<(), CliError> {
    if args.check {
        for change in
            migration::check_chain().map_err(|error| CliError::Usage(error.to_string()))?
        {
            println!(
                "{} → {}: added [{}], removed [{}]",
                change.from,
                change.to,
                change.added.join(", "),
                change.removed.join(", ")
            );
        }
        return Ok(());
    }
    let from = args
        .from
        .ok_or_else(|| CliError::Usage("--from is required".into()))?;
    let to = args.to.unwrap_or(Revision::CURRENT);
    migration::migrate("", from, to).map_err(|error| CliError::Usage(error.to_string()))?;
    let mut inputs = BTreeMap::new();
    for path in &args.paths {
        collect_files(path, path, &mut inputs)?;
    }
    let mut destinations = BTreeSet::new();
    let mut plans = Vec::new();
    for (path, relative) in inputs {
        let destination = args
            .output
            .as_ref()
            .map_or_else(|| path.clone(), |dir| dir.join(relative));
        if args.output.is_some()
            && (!destinations.insert(destination.clone()) || destination.symlink_metadata().is_ok())
        {
            return Err(CliError::Usage(format!(
                "destination already exists: {}",
                destination.display()
            )));
        }
        let before = fs::read_to_string(&path)?;
        let after = if path.extension().is_some_and(|ext| ext == "md") {
            migrate_markdown(&path, &before, from, to)?
        } else {
            migration::migrate(&before, from, to)
                .map_err(|error| migration_error(&path, &before, &error))?
        };
        plans.push(FilePlan {
            path,
            destination,
            before,
            after,
        });
    }
    for plan in plans {
        let changed = plan.before != plan.after;
        if args.dry_run {
            println!(
                "{} {}",
                if changed { "would migrate" } else { "checked" },
                plan.path.display()
            );
        } else if changed || args.output.is_some() {
            write_file(&plan, args.output.is_some())?;
            println!(
                "{} {}",
                if changed { "migrated" } else { "copied" },
                plan.destination.display()
            );
        }
    }
    Ok(())
}

fn collect_files(
    root: &Path,
    path: &Path,
    out: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<(), CliError> {
    let kind = path.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        if path == root {
            return Err(CliError::Usage(format!(
                "symbolic link: {}",
                path.display()
            )));
        }
    } else if kind.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !entry.file_name().to_string_lossy().starts_with('.') {
                collect_files(root, &entry.path(), out)?;
            }
        }
    } else if kind.is_file()
        && path
            .extension()
            .is_some_and(|ext| ext == "md" || ext == "neu")
    {
        let relative = if root == path {
            PathBuf::from(
                path.file_name()
                    .expect("a score file must have a file name"),
            )
        } else {
            path.strip_prefix(root)
                .expect("walk stays under its root")
                .to_owned()
        };
        out.entry(path.canonicalize()?).or_insert(relative);
    } else if path == root {
        return Err(CliError::Usage(format!(
            "expected a .neu or .md file or a directory: {}",
            path.display()
        )));
    }
    Ok(())
}

fn write_file(plan: &FilePlan, copy: bool) -> Result<(), CliError> {
    let parent = plan
        .destination
        .parent()
        .expect("destination is a file path");
    if copy && !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }
    let temp_dir = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let mut temporary = tempfile::NamedTempFile::new_in(temp_dir)?;
    temporary.write_all(plan.after.as_bytes())?;
    temporary
        .as_file()
        .set_permissions(plan.path.metadata()?.permissions())?;
    if copy {
        temporary
            .persist_noclobber(&plan.destination)
            .map_err(|error| error.error)?;
    } else {
        if plan.destination.symlink_metadata()?.is_symlink()
            || fs::read_to_string(&plan.destination)? != plan.before
        {
            return Err(io::Error::other(format!(
                "{} changed during migration",
                plan.destination.display()
            ))
            .into());
        }
        temporary
            .persist(&plan.destination)
            .map_err(|error| error.error)?;
    }
    Ok(())
}

fn migration_error(path: &Path, source: &str, error: &MigrationError) -> CliError {
    let location = error
        .byte()
        .filter(|byte| source.is_char_boundary(*byte))
        .map_or_else(
            || path.display().to_string(),
            |byte| {
                let (line, column) = line_column(source, byte);
                format!("{}:{line}:{column}", path.display())
            },
        );
    CliError::Usage(format!("{location}: {error}"))
}

fn line_column(source: &str, byte: usize) -> (usize, usize) {
    let prefix = &source[..byte];
    let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
    let column = prefix
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    (line, column)
}

struct Fence<'a> {
    marker: u8,
    width: usize,
    indent: usize,
    info: &'a str,
}

fn fence(line: &str) -> Option<Fence<'_>> {
    let head = line.trim_start_matches(' ');
    let indent = line.len() - head.len();
    let marker = *head.as_bytes().first()?;
    if indent > 3 || !matches!(marker, b'`' | b'~') {
        return None;
    }
    let width = head.bytes().take_while(|byte| *byte == marker).count();
    let info = head[width..].trim();
    (width >= 3 && (marker != b'`' || !info.contains('`'))).then_some(Fence {
        marker,
        width,
        indent,
        info,
    })
}

fn migrate_markdown(
    path: &Path,
    text: &str,
    from: Revision,
    to: Revision,
) -> Result<String, CliError> {
    let mut out = String::new();
    let mut lines = text.split_inclusive('\n').enumerate().peekable();
    while let Some((line_no, line)) = lines.next() {
        out.push_str(line);
        let Some(open) = fence(line) else {
            continue;
        };
        let mut block = String::new();
        while let Some((_, next)) = lines.peek() {
            if fence(next).is_some_and(|close| {
                close.info.is_empty() && close.marker == open.marker && close.width >= open.width
            }) {
                break;
            }
            block.push_str(next);
            lines.next();
        }
        let language = open.info.split_whitespace().next().unwrap_or_default();
        if matches!(language, "neu" | "neume") && !mdbook_include(&block) {
            let source = if open.indent == 0 {
                block.clone()
            } else {
                block
                    .split_inclusive('\n')
                    .map(|line| {
                        let spaces = line.bytes().take_while(|byte| *byte == b' ').count();
                        &line[spaces.min(open.indent)..]
                    })
                    .collect()
            };
            match migration::migrate(&source, from, to) {
                Ok(after) if after != source && (open.indent > 0 || lines.peek().is_none()) => {
                    return Err(CliError::Usage(format!(
                        "{}:{}: move the changed block to a closed, unindented fence and retry",
                        path.display(),
                        line_no + 1
                    )));
                }
                Ok(after) if after != source => block = after,
                Ok(_) => {}
                Err(MigrationError::Syntax {
                    revision,
                    byte,
                    near,
                }) if revision == from => {
                    let (line, column) = line_column(&source, byte);
                    crate::DiagnosticEmitter::current().warning(
                        "migration_fragment",
                        format!("review {}:{}:{column}: {revision} could not parse example near {near:?}",
                            path.display(), line_no + line + 1),
                    );
                }
                Err(
                    error @ MigrationError::Parse {
                        revision,
                        source: neume_dsl::WalkError::ParseFailed,
                    },
                ) if revision == from => {
                    crate::DiagnosticEmitter::current().warning(
                        "migration_fragment",
                        format!("review {}:{}: {error}", path.display(), line_no + 2),
                    );
                }
                Err(error) => return Err(migration_error(path, &source, &error)),
            }
        }
        out.push_str(&block);
        if let Some((_, closing)) = lines.next() {
            out.push_str(closing);
        }
    }
    Ok(out)
}

fn mdbook_include(block: &str) -> bool {
    let content = block.trim();
    !content.is_empty()
        && content.lines().all(|line| {
            let line = line.trim();
            line.is_empty()
                || (line.starts_with("{{#include ") || line.starts_with("{{#rustdoc_include "))
                    && line.ends_with("}}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_identity_keeps_prose_includes_indentation_and_other_languages() {
        let source = "Score:\r\n  ~~~neume\r\n  @bpm 127\r\n  ~~~\r\n\n```neume\n{{#include example.neu}}\n```\n\n````text\n```neume\ninvalid !\n```\n````\n";
        let migrated = migrate_markdown(
            Path::new("score.md"),
            source,
            Revision::V0_1_0,
            Revision::Head,
        )
        .unwrap();
        assert_eq!(source, migrated);
    }
}
