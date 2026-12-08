# Representing musical traditions without flattening them

A Neume package can encode selected features of a musical practice, such as
a phrase direction or the positions of strokes in a cycle. Performers also
learn through a repertoire, oral instruction, and practice with other
musicians. The tutorial models state which part they cover.

## What a registered model represents

The names `rast`, `theka_teental`, `colotomy_gendhing`,
`kotekan_polos_sangsih`, and `son_clave_3_2` identify particular registry
entries for computational models.

For example, the `rast` modal frame can record:

- a tuning registry key;
- allowed degrees in ascent and descent;
- structural roles such as tonic and ghammaz;
- constituent pitch regions;
- characteristic interval signatures.

The frame can guide a pitch operation. Touch, phrasing, regional
intonation, and the social meaning of performance remain outside it.

A rhythm model can place strokes at cycle phases. The placement is one
part of performing teental, a gendhing, son, or an Ottoman usul.

## Shared abstractions should expose differences

The workspace uses shared abstractions where their laws are genuinely shared:

- `CycleForm` represents an ordered, grouped cycle;
- `Punctuation` labels phases without owning a scheduler;
- `OnsetSet<N>` supplies rotation and Boolean operations on cyclic positions;
- the `role` transform partitions one source into complementary named parts;
- `ModalFrame` presents directed degrees to the general `quantize` and
  `mode_walk` transforms;
- `Signal`, `StreamSource`, and `SearchPlan` describe behavior independent of
  a genre registry.

`punctuate` schedules both `theka_teental` and `son_clave_3_2`. Each
registry entry retains its own cycle length, stroke names, grouping,
and provenance.

## Pitch membership and melodic direction

In many modal practices, hierarchy, direction, and characteristic phrases
shape how a melody moves between regions. A pitch list gives only its
available notes.

A `ModalFrame` stores ascent, descent, and named structural roles.
`quantize(:rast)` or `quantize(:yaman)` ensures membership in the registered
pitch carrier. A musician still supplies the maqam's sayr or the raga's
pakad.

In the tutorials, use `mode_walk` to generate a repeatable sketch, then
listen for the characteristics it leaves out.

## Equal divisions are explicit approximations

Digital output requires a pitch realization. The tutorial examples name
their tuning:

- `maqam_24edo` for the Rast study;
- `sruti_22` for the Hindustani study;
- ordinary MIDI 12-EDO where pitch is not the lesson.

The tuning names identify the approximation in the score. Intonation in
performance can depend on region, lineage, instrument, melodic direction,
and the phrase being played.

Modal transforms use a tuning interface. A revised tuning can change the
concrete pitches without changing the degree sequence or the transform's
contract.

## Determinism is an engineering property

Seeds, canonical registry order, and stable scheduling give readers and
tests the same computational result on repeated runs.

Book tests check syntax, scheduling, round trips, and registry integration.
Listening exercises ask musical questions about the result.

- Is the cycle's grouping audible?
- Where do the complementary parts interlock?
- Is a structural pole established and revisited?
- Does the result preserve the distinction the model was meant to expose?
- What important musical information remains outside the representation?

Those questions require ears, sources, and often a teacher or practitioner.

## Documentation carries provenance and limits

Each tradition tutorial:

1. links claims to institutional, scholarly, or practitioner-authored
   sources;
2. names the specific practice and distinguishes it from neighboring ones;
3. names what the current Neume object models;
4. names what it omits;
5. includes one canonical executable program for each stage.

The source links let readers check a claim in context and find material
beyond the score.

## What tests can and cannot say

`cargo test -p neume-dsl --test book_examples` verifies every canonical
program under `examples/book/`. Each one must be included by a new tutorial,
parse, schedule, unparse, and parse again.

Passing those checks keeps the published programs executable. Review its
style, attribution, history, and cultural framing against the cited sources
and, where possible, with practitioners.

## Related pages

- [Tutorials](../tutorials/index.md) for worked musical paths.
- [How to verify book examples](../how-to/verify-book-examples.md) for the
  executable documentation workflow.
- [Generative music reference](../reference/generative-surfaces.md) for
  signatures and registry boundaries.
- [Genre merge algebra](./genre-merge.md) for composition of descriptive
  genre data.
- [Recipe sections and merge](./recipe-section-merge.md) for the bridge between
  descriptive and executable objects.
