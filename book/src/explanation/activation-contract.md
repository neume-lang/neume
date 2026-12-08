# Why activation is a ten-stage claim

## In plain terms

The activation test follows a package from source to playback. It parses
and elaborates the score, checks its denotation, applies a transform,
realizes it, and schedules the result. It also unparses and reparses the
source, renders the music, and inspects the evidence behind what played.

All seven fixtures pass the ten stages, yielding 70 supported cells and 0
unsupported cells out of 70.

## From registration to activation

`PackageDefinition` checks the agreement between a package contract and its
implementations, including component keys, sorts, dependencies, capabilities,
provenance, modeling limits, and evidence for mathematical laws.

The activation test then installs the package into an application, resolves
its names from source, and follows its material through scheduling and
inspection.

## Activation stages

```mermaid
flowchart LR
    P["parse"] --> E["elaborate"]
    E --> D["denote"]
    E --> T["transform"]
    T --> R["realize"]
    R --> S["schedule"]
    P --> U["unparse"]
    U --> Q["reparse"]
    S --> O["render"]
    R --> I["inspect"]
    S --> I
```

Unparse and reparse exercise the editable source. Denotation produces the
structure that a view reads. Realization and scheduling prepare the material
that the renderer receives. The inspector relates the played events back
to the selection and its provenance.

Dropping any one stage leaves a realistic false positive:

- parse without elaborate can accept names that no registry provides;
- elaborate without transform can install a component that never executes;
- realize without schedule can select material that no playback path consumes;
- render without inspect can produce notes whose origin is unknowable;
- unparse without reparse can emit source the language cannot read.

## Application setup

The application selects bundled `PackageDefinition` values, freezes the
registry snapshot, and supplies realization boundaries to the generic
`neume-dsl` pipeline.

The parser recognizes package forms for tonal, serial, spectral, modal,
cyclic, and third-party packages. The scheduler consumes their
materialization plans through one interface.

The external echo fixture uses an application-owned package and exercises
all ten stages through the public API. It tests the same extension path
available to an outside package author.

## Fixture coverage

Each fixture exercises a distinct operation or integration path.

- tonal keyboard search uses symbolic harmony and global voicing;
- SATB counterpoint uses anchored multi-voice constraint search;
- serial realization preserves ordered pitch-class identity;
- spectral realization preserves exact ratios across lossy approximation;
- directional modal realization preserves movement and register;
- cyclic realization assigns complementary ensemble roles globally;
- external echo proves the extension seam is public.

The maqam, Javanese, and continuous-pitch tutorials exercise the shared
interfaces or focused carriers in executable examples.

## What the matrix measures

The test compares the matrix JSON with an execution ledger produced from
the fixtures. A supported cell records a stage the application completed
and for which it retained evidence.

The matrix measures integration for those fixtures. Device compatibility,
perceptual quality, and the adequacy of a musical model each need separate
evidence. Update the matrix with changes to the prerelease interfaces.

## Executable tutorials

The activation matrix uses small fixtures. The tutorial tests use complete
compositions to check musical details such as serial order, spectral ratio
error, modal contour, cyclic collision freedom, SATB correspondences,
scoped pathet evidence, and pitch-bend range policy.

```text
activation matrix    public path is connected
tutorial contract    documented composition uses it correctly
mdbook test          displayed code compiles independently
```

## Related pages

- [Bundled package activation](../reference/package-activation.md)
- [Verify a structural package from source to inspection](../how-to/verify-package-activation.md)
- [Architecture](./architecture.md)
- [Verification scopes and claim boundaries](./verification-limits.md)
