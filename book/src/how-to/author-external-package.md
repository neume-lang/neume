# Author an external musical package

A musical package can define a chord type, read and write chord symbols,
and choose voicings. The echo fixture supplies a minimal definition and
request handler you can build in a separate Cargo workspace.

## Start with an independent crate

Build the echo fixture against Neume's public package interface.

```bash
cargo test --manifest-path \
  crates/neume-package/tests/fixtures/external-tradition/Cargo.toml
```

Use the fixture's package definition and request handler as examples for
your own crate.

## Declare the complete public contract

Give each sort and component a stable key. The registry uses these
keys when it resolves a call. Include a description and sources with
the vocabulary you're publishing.

```rust,ignore
{{#include ../../../crates/neume-book-tests/tests/snippets.rs:external_package}}
```

The echo fixture registers one sort and shows how a constructor and
realizer pass a value of that sort through the public interface.

Use `ComponentKind` according to semantics:

- `Constructor` creates a value of a declared object sort.
- `Notation` parses or emits a representation owned by the package.
- `TypedTransform` maps declared source and target sorts.
- `Constraint` rejects inadmissible candidates.
- `Policy` ranks admissible candidates.
- `Realizer` crosses from abstract structure to a requested result sort.
- `Diagnostic` returns package vocabulary and remediation.

A register constraint rejects pitches an instrument cannot play. A
voice-leading policy ranks the remaining voicings by how far their notes
move from the preceding chord.

## Implement components through the public request/value boundary

Register each component by key and implement its `ComponentRequest`
handler. Decode the incoming `PackageValue` into the operation's input
type and encode the result as a package value. Return `ComponentError`
if the request has the wrong sort or structure.

## Certify models before registration

If the package declares an algebraic model, run its complete finite or bounded
checker before creating the `PackageDefinition`. Attach successful evidence
with `with_ready_model`; attach failures only in tests that prove registration
rejects them. Registration happens on the control thread and freezes an
immutable `RegistrySnapshot` for compilation and runtime use.

Use categories and groupoids for typed paths, generalized interval systems
for operations like transposition, free hierarchies for nested time, and
ensemble operads for roles. The realization engine can search candidates
using your package's constraints and policies.

## Test the downstream workflow

Test the package from a separate crate.

1. register the definition through `PackageRegistry`;
2. invoke notation or a constructor;
3. apply each transform class through its public registry;
4. produce a realization with correspondence and provenance;
5. materialize and schedule through a composition-root boundary;
6. parse, elaborate, denote, unparse, and reparse representative source;
7. reject malformed values, inapplicable operations, and missing
   capabilities;
8. project the package contract into Panproto/olog inspection.

The workspace acceptance tests check the scheduler source for dependencies on
specific external package names.

## Describe what the model represents

Name the sources and the features of the music you're representing.
If your voicing rule covers one choice of register or spelling, put
that qualification next to the rule. A reader who knows the musical
tradition should be able to tell which decisions the model makes
and which they still need to make.

## Related pages

- [Build and realize structure with a package](./use-structural-packages.md)
- [Representing traditions without flattening them](../explanation/representing-traditions.md)
- [Verification scopes and claim boundaries](../explanation/verification-limits.md)
- [Package and registry crate](../reference/crate-map.md)
