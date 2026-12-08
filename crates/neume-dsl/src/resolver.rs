//! Resolve imports through the native filesystem or an explicit project
//! snapshot. Both sources share parser, cycle, export, and merge behavior.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::ast::{Program, Stmt};
use crate::walk::parse;

/// Errors produced while resolving imports.
#[derive(Debug, Error)]
pub enum ResolverError {
    /// I/O failure reading an imported file.
    #[error("I/O reading `{path}`: {source}")]
    Io {
        /// Path that failed to load.
        path: PathBuf,
        /// Inner I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The imported file failed to parse.
    #[error("imported file `{path}` failed to parse")]
    Parse {
        /// Path that failed to parse.
        path: PathBuf,
    },
    /// Circular `import` chain.
    #[error(
        "circular import: {}",
        chain.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" -> ")
    )]
    CircularImport {
        /// Sequence of files in the cycle (in order of encounter).
        chain: Vec<PathBuf>,
    },
    /// A project path was invalid or would escape the snapshot's root.
    #[error("invalid or out-of-project module path `{path}`")]
    ProjectPath {
        /// Invalid path or reference as supplied by the caller.
        path: String,
    },
    /// A module was not supplied in the project snapshot.
    #[error("module `{path}` is missing from the project snapshot")]
    MissingProjectModule {
        /// Normalized path relative to the project root.
        path: PathBuf,
    },
    /// The snapshot contains two entries with the same path.
    #[error("duplicate project module `{path}`")]
    DuplicateProjectModule {
        /// Path of the duplicate module.
        path: PathBuf,
    },
    /// The supplied snapshot exceeds an import resource budget.
    #[error("project module snapshot exceeds the limit of {limit} {resource}")]
    ProjectLimit {
        /// Resource that exceeded its budget.
        resource: &'static str,
        /// Maximum amount of the named resource.
        limit: usize,
    },
}

/// Maximum number of files or search roots in a project module snapshot.
pub const MAX_PROJECT_MODULES: usize = 512;
/// Maximum total UTF-8 size of a project module snapshot.
pub const MAX_PROJECT_MODULE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum UTF-8 length of a logical project path or import reference.
pub const MAX_PROJECT_PATH_BYTES: usize = 1024;

/// Immutable module texts supplied by a project host before compilation.
///
/// Paths are canonical slash-separated names relative to the project root.
/// Text is borrowed from the host's snapshot. Loading, updating, and
/// authorizing that snapshot belong to the host.
pub struct ProjectModuleSource<'a> {
    files: BTreeMap<PathBuf, &'a str>,
    roots: Vec<PathBuf>,
}

impl<'a> ProjectModuleSource<'a> {
    /// Create a bounded source from `(path, text)` pairs and ordered search roots.
    /// An empty search root names the project root.
    pub fn new(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
        roots: &[&str],
    ) -> Result<Self, ResolverError> {
        if roots.len() > MAX_PROJECT_MODULES {
            return Err(ResolverError::ProjectLimit {
                resource: "module search roots",
                limit: MAX_PROJECT_MODULES,
            });
        }
        let roots = roots
            .iter()
            .map(|path| project_path(path, true))
            .collect::<Result<_, _>>()?;
        let mut source = Self {
            files: BTreeMap::new(),
            roots,
        };
        let mut bytes = 0_usize;
        for (path, text) in files {
            if source.files.len() == MAX_PROJECT_MODULES {
                return Err(ResolverError::ProjectLimit {
                    resource: "module files",
                    limit: MAX_PROJECT_MODULES,
                });
            }
            bytes = bytes.saturating_add(text.len());
            if bytes > MAX_PROJECT_MODULE_BYTES {
                return Err(ResolverError::ProjectLimit {
                    resource: "module source bytes",
                    limit: MAX_PROJECT_MODULE_BYTES,
                });
            }
            let path = project_path(path, false)?;
            if source.files.insert(path.clone(), text).is_some() {
                return Err(ResolverError::DuplicateProjectModule { path });
            }
        }
        Ok(source)
    }

    /// Resolve the imports of a parsed document relative to its project directory.
    /// An empty `base` names the project root.
    ///
    /// Imports try the local directory first, then the supplied search roots.
    /// Each directory is tried with the requested spelling and then with `.neu`
    /// appended. A parent-relative import can move within the project.
    pub fn resolve(&self, program: &Program, base: &str) -> Result<Program, ResolverError> {
        resolve_modules(program, project_path(base, true)?, self)
    }
}

fn validate_project_reference(path: &str) -> Result<(), ResolverError> {
    if path.len() > MAX_PROJECT_PATH_BYTES {
        return Err(ResolverError::ProjectLimit {
            resource: "module path bytes",
            limit: MAX_PROJECT_PATH_BYTES,
        });
    }
    if path.is_empty()
        || path.starts_with('/')
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
    {
        return Err(ResolverError::ProjectPath {
            path: path.to_owned(),
        });
    }
    Ok(())
}

fn project_path(path: &str, allow_root: bool) -> Result<PathBuf, ResolverError> {
    if allow_root && path.is_empty() {
        return Ok(PathBuf::new());
    }
    validate_project_reference(path)?;
    if path.split('/').all(|part| !matches!(part, "" | "." | "..")) {
        Ok(PathBuf::from(path))
    } else {
        Err(ResolverError::ProjectPath {
            path: path.to_owned(),
        })
    }
}

fn join_project_reference(base: &Path, reference: &str) -> Option<PathBuf> {
    let mut parts: Vec<_> = base
        .to_str()?
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for part in reference.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| PathBuf::from(parts.join("/")))
}

trait ModuleSource {
    fn locate(&self, base: &Path, reference: &str) -> Result<PathBuf, ResolverError>;
    fn read(&self, path: &Path) -> Result<Cow<'_, str>, ResolverError>;
}

impl ModuleSource for ProjectModuleSource<'_> {
    fn locate(&self, base: &Path, reference: &str) -> Result<PathBuf, ResolverError> {
        validate_project_reference(reference)?;
        if matches!(reference.rsplit('/').next(), Some("" | "." | "..")) {
            return Err(ResolverError::ProjectPath {
                path: reference.to_owned(),
            });
        }
        let local =
            join_project_reference(base, reference).ok_or_else(|| ResolverError::ProjectPath {
                path: reference.to_owned(),
            })?;
        let extension = format!("{reference}.neu");
        for directory in std::iter::once(base).chain(self.roots.iter().map(PathBuf::as_path)) {
            for name in [reference, extension.as_str()] {
                if let Some(path) = join_project_reference(directory, name)
                    && self.files.contains_key(&path)
                {
                    return Ok(path);
                }
            }
        }
        Err(ResolverError::MissingProjectModule { path: local })
    }

    fn read(&self, path: &Path) -> Result<Cow<'_, str>, ResolverError> {
        self.files
            .get(path)
            .map(|text| Cow::Borrowed(*text))
            .ok_or_else(|| ResolverError::MissingProjectModule {
                path: path.to_path_buf(),
            })
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
struct FilesystemModules<'a> {
    roots: &'a [PathBuf],
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl ModuleSource for FilesystemModules<'_> {
    fn locate(&self, base: &Path, reference: &str) -> Result<PathBuf, ResolverError> {
        let resolved = resolve_module_path(base, self.roots, reference);
        Ok(resolved.canonicalize().unwrap_or(resolved))
    }

    fn read(&self, path: &Path) -> Result<Cow<'_, str>, ResolverError> {
        std::fs::read_to_string(path)
            .map(Cow::Owned)
            .map_err(|source| ResolverError::Io {
                path: path.to_path_buf(),
                source,
            })
    }
}

/// Resolve every `ImportDecl` reachable from `prog` and return a
/// merged `Program` whose statement list contains every imported
/// declaration in source order followed by the host program's own
/// declarations.
/// Lifecycle hooks belong to the explicitly opened composition.
///
/// `base` is the directory imports are resolved against (typically
/// the parent directory of the host `.neu` file).
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn resolve_imports(prog: &Program, base: &Path) -> Result<Program, ResolverError> {
    resolve_imports_with_roots(prog, base, &[])
}

/// Resolve imports relative to the importing file, then through ordered
/// project module roots.
///
/// Project tooling resolves each root relative to its `.neume-spec.toml`
/// before calling this function. The resolver performs no network or registry
/// access. Caller order is significant only when two roots contain the same
/// module path; a normalized project specification supplies roots in stable
/// identity order.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn resolve_imports_with_roots(
    prog: &Program,
    base: &Path,
    module_roots: &[PathBuf],
) -> Result<Program, ResolverError> {
    resolve_modules(
        prog,
        base.to_path_buf(),
        &FilesystemModules {
            roots: module_roots,
        },
    )
}

struct ImportFrame<'a> {
    program: Cow<'a, Program>,
    base: PathBuf,
    next_statement: usize,
    merged: Vec<Stmt>,
}

impl<'a> ImportFrame<'a> {
    fn new(program: Cow<'a, Program>, base: PathBuf) -> Self {
        Self {
            program,
            base,
            next_statement: 0,
            merged: Vec::new(),
        }
    }

    fn next_import(&mut self) -> Option<(&Path, &str)> {
        while let Some(statement) = self.program.statements.get(self.next_statement) {
            self.next_statement += 1;
            if let Stmt::ImportDecl { source, .. } = statement {
                return Some((&self.base, source));
            }
        }
        None
    }

    fn finish(mut self) -> Program {
        self.merged.extend(
            self.program
                .into_owned()
                .statements
                .into_iter()
                .filter(|stmt| !matches!(stmt, Stmt::ImportDecl { .. })),
        );
        Program {
            statements: self.merged,
        }
    }
}

fn resolve_modules(
    prog: &Program,
    base: PathBuf,
    source: &impl ModuleSource,
) -> Result<Program, ResolverError> {
    let mut visited = HashSet::new();
    let mut chain = Vec::new();
    let mut frames = vec![ImportFrame::new(Cow::Borrowed(prog), base)];
    loop {
        let frame = frames
            .last_mut()
            .expect("the root frame remains until completion");
        if let Some((base, reference)) = frame.next_import() {
            let path = source.locate(base, reference)?;
            if chain.contains(&path) {
                chain.push(path);
                return Err(ResolverError::CircularImport { chain });
            }
            if !visited.insert(path.clone()) {
                continue;
            }
            let text = source.read(&path)?;
            let program = parse(&text).map_err(|_| ResolverError::Parse { path: path.clone() })?;
            let nested_base = path
                .parent()
                .map_or_else(|| base.to_path_buf(), Path::to_path_buf);
            chain.push(path);
            frames.push(ImportFrame::new(Cow::Owned(program), nested_base));
            continue;
        }

        let finished = frames.pop().unwrap().finish();
        let Some(parent) = frames.last_mut() else {
            return Ok(finished);
        };
        chain.pop();
        let exports = collect_exports(&finished);
        parent
            .merged
            .extend(finished.statements.into_iter().filter(|stmt| {
                !matches!(stmt, Stmt::ExportDecl { .. } | Stmt::HookDecl { .. })
                    && (exports.is_empty() || stmt_is_exported(stmt, &exports))
            }));
    }
}

/// Map a module reference to a file path under `base`. The reference
/// is tried verbatim first; when no file exists there, the `.neu`
/// extension is appended so `import 'genres/techno'` resolves to a
/// sibling `genres/techno.neu`. When neither exists the verbatim join
/// is returned so the caller's read surfaces an error naming the
/// module exactly as it was written.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn resolve_module_path(base: &Path, module_roots: &[PathBuf], source: &str) -> PathBuf {
    for root in std::iter::once(base).chain(module_roots.iter().map(PathBuf::as_path)) {
        let direct = root.join(source);
        if direct.exists() {
            return direct;
        }
        let with_ext = root.join(format!("{source}.neu"));
        if with_ext.exists() {
            return with_ext;
        }
    }
    base.join(source)
}

/// Return whether one declared binding is visible to an importing source.
///
/// A module without an `export` statement exposes every binding. When one or
/// more export statements are present, only their named bindings are visible.
/// Both module sources use this visibility rule.
#[must_use]
pub fn is_exported_binding(program: &Program, name: &str) -> bool {
    let exports = collect_exports(program);
    exports.is_empty() || exports.contains(name)
}

/// Collect every name declared in an `export` statement at the top
/// level of `prog`. Multiple `export` statements concatenate.
fn collect_exports(prog: &Program) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for s in &prog.statements {
        if let Stmt::ExportDecl { names, .. } = s {
            for n in names {
                out.insert(n.clone());
            }
        }
    }
    out
}

/// `true` if `stmt` declares a name listed in `exports`. Statements
/// that don't introduce a binding (e.g. side-effecting directives)
/// are *always* re-exported because they don't have a single owning
/// name; an import that wants to suppress them should not pull them
/// in to begin with.
fn stmt_is_exported(stmt: &Stmt, exports: &std::collections::BTreeSet<String>) -> bool {
    match stmt {
        Stmt::LetDecl { name, .. }
        | Stmt::TransformDecl { name, .. }
        | Stmt::ConstraintDecl { name, .. }
        | Stmt::MacroDecl { name, .. }
        | Stmt::PerformanceMacroDecl { name, .. }
        | Stmt::ModuleDecl { name, .. }
        | Stmt::ModuleSignatureDecl { name, .. }
        | Stmt::ModuleApplyDecl { name, .. }
        | Stmt::VoiceDecl { name, .. }
        | Stmt::BusDecl { name, .. }
        | Stmt::CueDecl { name, .. }
        | Stmt::OnCueDecl { name, .. }
        | Stmt::ModDecl { name, .. } => exports.contains(name),
        // Sections, theory declarations, directives, scenes, sends,
        // surfaces, mappings, on-load handlers, etc. carry no
        // single "binding name", so by convention they are always
        // re-exported when present in an imported file. The host
        // program can shadow them with its own.
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let path = dir.join(name);
        let mut f = std::fs::File::create(&path).expect("create");
        f.write_all(content.as_bytes()).expect("write");
        path
    }

    #[test]
    fn merges_imported_statements_in_source_order() {
        let dir = temp_dir();
        write_file(
            dir.path(),
            "lib.neu",
            "let subj = \"60 62 64 65\"\nbus piano : synth 'epiano'\n",
        );
        let main = "import 'lib.neu'\nvoice melody on piano = subj\n";
        let prog = parse(main).expect("parse");
        let merged = resolve_imports(&prog, dir.path()).expect("resolve");
        // lib.neu contributed `let subj` and `bus piano`; main
        // contributed `voice melody`.
        let names: Vec<&'static str> = merged
            .statements
            .iter()
            .map(|s| match s {
                Stmt::LetDecl { .. } => "let",
                Stmt::BusDecl { .. } => "bus",
                Stmt::VoiceDecl { .. } => "voice",
                _ => "other",
            })
            .collect();
        assert_eq!(names, vec!["let", "bus", "voice"]);
    }

    #[test]
    fn surfaces_circular_imports() {
        let dir = temp_dir();
        write_file(dir.path(), "a.neu", "import 'b.neu'\n");
        write_file(dir.path(), "b.neu", "import 'a.neu'\n");
        let main = "import 'a.neu'\n";
        let prog = parse(main).expect("parse");
        let err = resolve_imports(&prog, dir.path()).expect_err("should cycle");
        match err {
            ResolverError::CircularImport { chain } => {
                assert!(chain.iter().any(|p| p.ends_with("a.neu")));
                assert!(chain.iter().any(|p| p.ends_with("b.neu")));
            }
            other => panic!("expected CircularImport, got {other:?}"),
        }
    }

    #[test]
    fn export_list_filters_imported_decls() {
        let dir = temp_dir();
        write_file(
            dir.path(),
            "lib.neu",
            "let public = \"60 62\"\nlet private = \"64 65\"\nexport public\n",
        );
        let main = "import 'lib.neu'\n";
        let prog = parse(main).expect("parse");
        let merged = resolve_imports(&prog, dir.path()).expect("resolve");
        // Only `let public` should survive; `let private` is dropped
        // because the imported file's `export` list excludes it.
        let let_names: Vec<&str> = merged
            .statements
            .iter()
            .filter_map(|s| match s {
                Stmt::LetDecl { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(let_names, vec!["public"]);
    }

    #[test]
    fn no_export_list_imports_everything() {
        let dir = temp_dir();
        write_file(dir.path(), "lib.neu", "let a = \"60\"\nlet b = \"64\"\n");
        let main = "import 'lib.neu'\n";
        let prog = parse(main).expect("parse");
        let merged = resolve_imports(&prog, dir.path()).expect("resolve");
        let let_names: Vec<&str> = merged
            .statements
            .iter()
            .filter_map(|s| match s {
                Stmt::LetDecl { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(let_names, vec!["a", "b"]);
    }

    #[test]
    fn extensionless_reference_resolves_to_neu_sibling() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.path().join("genres")).expect("mkdir");
        write_file(
            &dir.path().join("genres"),
            "techno.neu",
            "let techno_pulse = \"bd bd bd bd\"\n",
        );
        // The import omits the `.neu` extension; the resolver appends
        // it when the verbatim path is absent.
        let main = "import 'genres/techno'\n";
        let prog = parse(main).expect("parse");
        let merged = resolve_imports(&prog, dir.path()).expect("resolve");
        let let_names: Vec<&str> = merged
            .statements
            .iter()
            .filter_map(|s| match s {
                Stmt::LetDecl { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(let_names, vec!["techno_pulse"]);
    }

    #[test]
    fn project_module_roots_are_searched_after_the_importing_directory() {
        let dir = temp_dir();
        let source_dir = dir.path().join("source");
        let module_root = dir.path().join("modules");
        std::fs::create_dir_all(&source_dir).expect("source dir");
        std::fs::create_dir_all(&module_root).expect("module root");
        write_file(
            &module_root,
            "shared.neu",
            "let shared_motif = \"60 64 67\"\n",
        );
        let program = parse("import 'shared'\n").expect("parse");
        let merged = resolve_imports_with_roots(&program, &source_dir, &[module_root])
            .expect("resolve through project root");
        assert!(merged.statements.iter().any(|statement| matches!(
            statement,
            Stmt::LetDecl { name, .. } if name == "shared_motif"
        )));
    }

    #[test]
    fn public_path_resolution_has_the_same_local_then_project_precedence() {
        let dir = temp_dir();
        let source_dir = dir.path().join("source");
        let module_root = dir.path().join("modules");
        std::fs::create_dir_all(&source_dir).expect("source dir");
        std::fs::create_dir_all(&module_root).expect("module root");
        write_file(&source_dir, "shared.neu", "let local = 1\n");
        write_file(&module_root, "shared.neu", "let project = 1\n");

        let resolved = resolve_module_path(&source_dir, &[module_root], "shared");
        assert_eq!(resolved, source_dir.join("shared.neu"));
    }

    #[test]
    fn public_path_resolution_preserves_parent_relative_imports() {
        let dir = temp_dir();
        let source_dir = dir.path().join("pieces").join("study");
        let module_dir = dir.path().join("pieces").join("modules");
        std::fs::create_dir_all(&source_dir).unwrap();
        std::fs::create_dir_all(&module_dir).unwrap();
        write_file(&module_dir, "shared.neu", "let shared = 1\n");
        assert_eq!(
            resolve_module_path(&source_dir, &[], "../modules/shared"),
            source_dir.join("../modules/shared.neu")
        );
    }

    #[test]
    fn public_path_resolution_preserves_missing_source_for_io_diagnostics() {
        let dir = temp_dir();
        let resolved = resolve_module_path(dir.path(), &[], "missing");
        assert_eq!(resolved, dir.path().join("missing"));
    }

    #[test]
    fn exported_binding_query_matches_import_visibility() {
        let program = parse("let public = 1\nlet private = 2\nexport public\n").unwrap();
        assert!(is_exported_binding(&program, "public"));
        assert!(!is_exported_binding(&program, "private"));
        let open = parse("let visible = 1\n").unwrap();
        assert!(is_exported_binding(&open, "visible"));
    }

    #[test]
    fn missing_file_surfaces_io_error() {
        let dir = temp_dir();
        let main = "import 'nope.neu'\n";
        let prog = parse(main).expect("parse");
        let err = resolve_imports(&prog, dir.path()).expect_err("should fail");
        assert!(matches!(err, ResolverError::Io { .. }));
    }

    #[test]
    fn project_and_native_sources_merge_the_same_import_graph() {
        let files = [
            ("scores/shared.neu", "let local = \"60\"\n"),
            ("modules/shared", "let shadowed = \"61\"\n"),
            (
                "modules/part.neu",
                "import 'cells'\nexport motif\n@on_load\n    let hook = 1\n",
            ),
            (
                "modules/cells.neu",
                "let motif = \"64\"\nlet hidden = \"66\"\n",
            ),
        ];
        let program = parse(concat!(
            "import 'shared'\n",
            "import 'part'\n",
            "import '../modules/./part.neu'\n",
            "let main = \"67\"\n",
        ))
        .unwrap();
        let project = ProjectModuleSource::new(files, &["modules"]).unwrap();
        let portable = project.resolve(&program, "scores").unwrap();
        let folder = temp_dir();
        for (name, text) in files {
            let file = folder.path().join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let native = resolve_imports_with_roots(
            &program,
            &folder.path().join("scores"),
            &[folder.path().join("modules")],
        )
        .unwrap();
        assert_eq!(portable, native);
        let visible = portable
            .statements
            .iter()
            .map(|statement| match statement {
                Stmt::LetDecl { name, .. } => name.as_str(),
                other => panic!("unexpected imported declaration {other:?}"),
            })
            .collect::<Vec<_>>();
        assert_eq!(visible, ["local", "motif", "main"]);
    }

    #[test]
    fn project_imports_reject_escape_and_detect_normalized_cycles() {
        let project = ProjectModuleSource::new(
            [
                ("a.neu", "import 'nested/b'\n"),
                ("nested/b.neu", "import '.././a.neu'\n"),
            ],
            &["nested"],
        )
        .unwrap();
        for reference in ["../a.neu", "/a.neu", "C:/a.neu", "nested\\b.neu"] {
            let program = Program {
                statements: vec![Stmt::ImportDecl {
                    span: crate::ast::Span::default(),
                    source: reference.to_owned(),
                    alias: String::new(),
                }],
            };
            assert!(matches!(
                project.resolve(&program, ""),
                Err(ResolverError::ProjectPath { path }) if path == reference
            ));
        }
        let cycle = project
            .resolve(&parse("import 'a'\n").unwrap(), "")
            .unwrap_err();
        assert!(matches!(cycle, ResolverError::CircularImport { chain }
            if chain == [PathBuf::from("a.neu"), PathBuf::from("nested/b.neu"), PathBuf::from("a.neu")]));
        let missing = project
            .resolve(&parse("import 'missing'\n").unwrap(), "")
            .unwrap_err();
        assert!(
            matches!(missing, ResolverError::MissingProjectModule { path } if path == Path::new("missing"))
        );
    }

    #[test]
    fn project_snapshot_limits_and_path_identity_are_checked_up_front() {
        let names = (0..=MAX_PROJECT_MODULES)
            .map(|index| format!("module{index}.neu"))
            .collect::<Vec<_>>();
        assert!(matches!(
            ProjectModuleSource::new(names.iter().map(|name| (name.as_str(), "")), &[]),
            Err(ResolverError::ProjectLimit {
                resource: "module files",
                limit: MAX_PROJECT_MODULES
            })
        ));
        let large = " ".repeat(MAX_PROJECT_MODULE_BYTES / 2 + 1);
        assert!(matches!(
            ProjectModuleSource::new([("a.neu", large.as_str()), ("b.neu", large.as_str())], &[]),
            Err(ResolverError::ProjectLimit {
                resource: "module source bytes",
                limit: MAX_PROJECT_MODULE_BYTES
            })
        ));
        assert!(matches!(
            ProjectModuleSource::new([("a.neu", ""), ("a.neu", "")], &[]),
            Err(ResolverError::DuplicateProjectModule { .. })
        ));
        assert!(matches!(
            ProjectModuleSource::new([("parts/../a.neu", "")], &[]),
            Err(ResolverError::ProjectPath { .. })
        ));
        assert!(matches!(
            ProjectModuleSource::new([], &["../modules"]),
            Err(ResolverError::ProjectPath { .. })
        ));
        let oversized = "a".repeat(MAX_PROJECT_PATH_BYTES + 1);
        assert!(matches!(
            ProjectModuleSource::new([(oversized.as_str(), "")], &[]),
            Err(ResolverError::ProjectLimit {
                resource: "module path bytes",
                limit: MAX_PROJECT_PATH_BYTES
            })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn native_imports_follow_realpath_for_nested_lookup_and_deduplication() {
        let folder = temp_dir();
        let real = folder.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let module = write_file(&real, "lib.neu", "import 'cells'\n");
        write_file(&real, "cells.neu", "let motif = \"64\"\n");
        std::os::unix::fs::symlink(module, folder.path().join("alias.neu")).unwrap();
        let program = parse("import 'alias'\nimport 'real/lib.neu'\n").unwrap();
        let merged = resolve_imports(&program, folder.path()).unwrap();
        assert!(
            matches!(merged.statements.as_slice(), [Stmt::LetDecl { name, .. }] if name == "motif")
        );
    }
}
