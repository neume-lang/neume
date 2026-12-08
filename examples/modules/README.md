# Reuse a source module

To reuse a pulse in several scores, define it in a `.neu` module and
import that module from each score. The `genres/` modules illustrate
this with dub and techno. The `tradition/` modules include documented
sources and scope for their musical material.

Declare `examples/modules` as a module root in your project's spec.
A score in that project can then use the following import.

```neume
import 'genres/techno'

voice doubled on techno_kit = techno_pulse
```

Here is a root you can add to a project spec at the repository top
level.

```toml
schema_version = 2

[[module_roots]]
id = "repository-examples"
path = "examples/modules"
license = "MIT"
permissions = []
```

Use an `export` declaration to choose which bindings an importer can
see. Without one, the module exposes all its declared bindings. The
editor follows the same resolver as the CLI. To find definitions in
unopened modules, give the language server the verified project lock.
[Project spec and lock](../../book/src/reference/project-specification.md) ·
[Language server](../../book/src/reference/language-server.md)
