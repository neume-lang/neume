# Share a score revision on AT Protocol

A *composition record* gives people a stable place to find the selected
version of a score. A *revision record* identifies the selected source bytes
and can carry the editable Neume program or a projection of its realized
structure. A strong
reference pairs that record's AT URI with its content ID, or CID. This lets a
reader ask for the revision they saw earlier, even if the author has selected
another revision in the meantime.

## Preview and verify a revision

From a checkout, preview the MIT-licensed Cycle Flower fixture. Neume
realizes the score with its standard package registry, then Panproto
checks the projection against the pinned Lexicon. The JSON shows the
pointed cycle, its 3/6/3 density hierarchy, and the realized roles.

```sh
cargo run --locked -p neume-atproto -- preview \
  examples/book/cyclic-interlocking/cycle-flower.neu \
  --composition at://did:plc:aaaaaaaaaaaaaaaaaaaaaaaa/org.neumelang.score.composition/3ltest2222222 \
  --created-at 2026-11-29T00:00:00Z --license MIT > revision.json
cargo run --locked -p neume-atproto -- verify revision.json \
  examples/book/cyclic-interlocking/cycle-flower.neu
```

The second command compares the revision with the exact source file. Use
`check-identity` to check that the retained projection also survives an
identity migration through Panproto. With the Yaman in Teental fixture,
look for the declared tuning, cycle, and voice identities.

## Publish and import on a test server

A *personal data server* (PDS) holds an account's records. The Docker
check starts a disposable PDS, writes two revisions, updates the
composition pointer atomically, and reads each exact revision back by CID.
It also checks rejection of a stale pointer update and verifies the
imported source bytes. The earlier revision's URI and CID still identify its bytes after the
pointer moves.

```sh
integrations/atproto/test-docker.sh
```

Read the protocol guide to run these steps individually. The supplied client connects to a loopback PDS. To make these definitions
resolvable on the network, a maintainer has to publish the Lexicons and
configure their DNS authority. [Publish the Lexicons](#schema-authority)
[Commands, pinned Lexicons, and Docker rehearsal](https://github.com/neume-lang/neume/tree/main/integrations/atproto)

## Editable program JSON

`org.neumelang.score.revision` can carry the tree as `program` or point to
a checked `programDocument` blob. Both forms use the same definitions.
The source blob preserves exact formatting and comments. The editable
tree preserves written types and holes, module signatures and
applications, effect and lens checks, macro gestures, and CV calibration
endpoints. When another host prepares the score, it supplies its own
provider attachments and selects its physical audio and MIDI devices.
[Source migration](../how-to/migrate-source.md) ·
[Runtime providers](integration-contracts.md#runtime-providers)

| Lexicon | Defines |
| --- | --- |
| `org.neumelang.program.defs` | The ordered program, source ranges, mini-notation, and shared musical types |
| `org.neumelang.program.statement` | Statements, including directives, buses, voices, scenes, imports, and modules |
| `org.neumelang.program.expression` | Expressions, including typed calls, pattern operations, and solve and automation expressions |
| `org.neumelang.score.composition` | A title and a strong reference to the revision currently selected by the author |
| `org.neumelang.score.revision` | The exact source, optional program and attachments, and references for parent and remix history |

A node that admits more than one form carries its discriminator in
`$type`. For instance, a call and a quoted pattern carry different
types even when they're both used as a voice's source expression.
Unions are open so a future dialect can add variants. A reader that
can't interpret a variant can retain the record and its CID while
asking a compatible Neume version to edit that node.

Neume encodes small integers as integers. Wide integers and finite
floating-point values use decimal strings, so an AT Protocol client
can carry a 64-bit seed or a fractional tempo exactly. A package call
carries its name and arguments. Its definition and renderer still
come from the relevant Neume registry. Panproto loads the Lexicon
bundle as a schema graph. To check the graph and round-trip a standalone
program through it, run `neume-atproto check-program-identity program.json`.
The standard AT Protocol validator checks the encoded record.
[AT Protocol data model](https://atproto.com/specs/data-model) ·
[Lexicon files](https://github.com/neume-lang/neume/tree/main/crates/neume-atproto/lexicons) ·
[Share an editable program](../how-to/share-a-program.md)

## Schema authority

The names under `org.neumelang.score.*` and `org.neumelang.program.*` resolve
through `_lexicon.score.neumelang.org` and `_lexicon.program.neumelang.org`,
respectively. A maintainer with control of those records publishes the
`org.neumelang.*` definitions as `com.atproto.lexicon.schema` records with
each NSID as its record key, then points the DNS entries at the
publishing account's DID. Once published, add optional fields or
variants to open unions. Use a new schema name for a breaking change.
[Publishing Lexicons](https://atproto.com/guides/publishing-lexicons) ·
[Lexicon evolution](https://atproto.com/specs/lexicon#lexicon-evolution)

## Attach audio or a checked project

A revision can reference an audio excerpt or a checked project bundle.
Each attachment has its own authorization. To share an excerpt, render
it for the source revision and verify the digest before upload. If you
need the supporting project files, use a checked bundle with the required
content and licenses.

When importing a remix, verify the source and any attachments you use.
Keep the original revision's strong reference with your copy so a
reader can look up which revision you started from.
[Bundle format and host requirements](project-bundles.md) ·
[Attachment and remix commands](https://github.com/neume-lang/neume/tree/main/integrations/atproto#include-a-checked-bundle-or-an-audio-preview)

## Browse verified revisions

`DiscoveryIndex` can look up selected revisions by author, cycle
groups, tuning, the realization package, or remix origin. The caller
supplies a verified feed or a complete backfill. The index checks
content hashes, accounts for record deletion and account deactivation,
and pauses at a sequence gap until you load an authoritative snapshot.
It can save and restore a local checkpoint and filter a block list
when you browse.

For a browser view of one verified revision, generate its static
revision page. The page shows the revision URI and CID, tuning, cycle,
and a table pairing outputs with roles and correspondence IDs. Its
downloads include the exact source and any checked attachments available
with that revision.
[Verified discovery](https://github.com/neume-lang/neume/tree/main/integrations/atproto#browse-verified-compositions)

## Share a recording or a listen

The local music-service adapters prepare payloads against pinned schemas.
The Bluesky card links to a revision page. The plyr.fm handoff includes
the approved audio digest and the uploader's choice about original
downloads. The Teal adapter prepares a play record from an opted-in
listening observation with its actual playback URL. A render or preview
by itself supplies no listening observation.

Check the destination account, visibility, and revision reference before
posting, uploading, or recording a listen. The local PDS checks the
record boundaries. Each live service controls display, playback, and
indexing for its destination.
[Track handoff and payload fields](https://github.com/neume-lang/neume/tree/main/integrations/atproto#prepare-a-track-handoff)
