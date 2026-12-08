# Share a Neume score revision over AT Protocol

Share the particular revision of *Cycle Flower* you want someone to
rearrange. They can recover the exact source, edit the typed program
in a JSON client, and listen to a verified recording if you included
one. A composition selects a revision. A *strong reference* uses the
revision's AT URI and CID, so access to that record does not depend
on the composition's later selections.
[Cycle Flower](../../examples/book/cyclic-interlocking/cycle-flower.neu)

## Share the editable program

From the checkout, use `preview-program` to produce a revision with
an editable program. The example uses a test composition URI.

```console
cargo run --locked -p neume-atproto -- preview-program \
  examples/book/cyclic-interlocking/cycle-flower.neu \
  --composition at://did:plc:aaaaaaaaaaaaaaaaaaaaaaaa/org.neumelang.score.composition/3ltest2222222 \
  --created-at 2026-11-29T12:00:00Z --license MIT > cycle-revision.json
```

If the inline record is too large, add `--program-document program.json`.
Give `prepare` and `publish` the resulting record and
`--program-document program.json`. When publishing, pass the attachment's
digest with `--program-document-approval`. To fetch the separate JSON
while remixing, add `--include-program-document`.

An inline program is saved as `program.json` when you remix. Open it
with `decode-program` to get canonical source. Use `verify` to compare
the inline program with the exact source. For a separate document, run
`verify-program-document RECORD PROGRAM SOURCE`. The client runs the
same checks when it prepares, writes, and reads an editable program.
[Editable program guide](../../book/src/how-to/share-a-program.md)

## Preview the source you'll share

Use `preview` when you want a small projection of a realized score
along with its exact source. For this form, the record includes the
standard registry and package versions. For *Cycle Flower*, you can inspect two groups of
eight pulses, the 3/6/3-cycle density hierarchy, and the complementary and
boundary roles. In *Yaman in Teental*, you can find `sruti_22`, Teental, and the
`gat.cutoff` parameter. The revision records exact owner identities and
preserves the original UTF-8 source in a blob. It lists what the public
projection omits, including exact rendered pitch, parameter values, audio,
project locks, bundles, and host resources. [Yaman in Teental](../../examples/book/hindustani/04-yaman-in-teental.neu)

Run this from the repository root with the destination composition URI and
license you intend to use. The example chooses a local test identity.

```console
cargo run --locked -p neume-atproto -- preview \
  examples/book/cyclic-interlocking/cycle-flower.neu \
  --composition at://did:plc:aaaaaaaaaaaaaaaaaaaaaaaa/org.neumelang.score.composition/3ltest2222222 \
  --created-at 2026-11-29T12:00:00.000Z --license MIT > cycle-revision.json
cargo run --locked -p neume-atproto -- verify cycle-revision.json \
  examples/book/cyclic-interlocking/cycle-flower.neu
cargo run --locked -p neume-atproto -- check-identity cycle-revision.json
```

`verify` checks the blob CID, length, media type, and source SHA-256. The
identity check runs Panproto on the fields declared by the pinned Lexicons.
Keep the original record when you inspect an extension field the client
hasn't learned. Its CID covers those fields too. For this preview, use a
self-contained `.neu` source with the standard package assembly.
[Pinned Lexicons](../../crates/neume-atproto/lexicons/)

## Publish and read on a local test PDS

The published address contains an account DID, a collection and a timestamp
ID (TID). We'll use `org.neumelang.score.composition` and
`org.neumelang.score.revision` on a loopback Personal Data Server (PDS). The test
client connects to a loopback origin. The `org.neumelang.*` definitions can
be published by the namespace authority once a maintainer has set up
its DID and DNS records. [Schema authority](../../book/src/reference/score-sharing.md#schema-authority)

Start a disposable test PDS with the same image used in CI. Keep it running
while you use the score client in another terminal.

```console
docker build -t neume-pds-test integrations/atproto
docker run --rm --init --cap-drop=ALL -p 127.0.0.1:2583:2583 neume-pds-test
```

Install the client with `npm ci --omit=dev --prefix integrations/atproto`.
Create a disposable account and export its session values in the shell that
will run the score client. In Bash or Zsh, the following command reads the
values directly into shell variables.

```sh
read -r NEUME_TEST_PDS_DID NEUME_TEST_PDS_TOKEN < <(
  node --input-type=module <<'JS'
import { randomUUID } from 'node:crypto';

const response = await fetch('http://127.0.0.1:2583/xrpc/com.atproto.server.createAccount', {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({
    handle: 'composer.test',
    email: 'composer@example.test',
    password: randomUUID(),
  }),
});
if (!response.ok) throw new Error(`Test account creation failed (${response.status})`);
const { did, accessJwt } = await response.json();
console.log(did, accessJwt);
JS
)
export NEUME_TEST_PDS_DID NEUME_TEST_PDS_TOKEN
```

The token stays out of the preview and receipt. Use the value of
`NEUME_TEST_PDS_DID` in place of the example DID and rerun the Rust preview
before preparing the write.
[Account creation XRPC](https://github.com/bluesky-social/atproto/blob/main/lexicons/com/atproto/server/createAccount.json)

```console
node integrations/atproto/score-share.mjs prepare \
  --service http://localhost:2583 --record cycle-revision.json \
  --source examples/book/cyclic-interlocking/cycle-flower.neu \
  --title 'Cycle Flower' --revision-key 3ltest2222223 > publication.json
```

Open `publication.json` and read the account, selected source, and both records
before you copy the `confirmation` digest. Compare the source and license with
what you want to share. Anyone who can read a public repository can keep a copy
of the published source.

```console
read -r reviewed_confirmation
node integrations/atproto/score-share.mjs publish \
  --service http://localhost:2583 --record publication.json \
  --source examples/book/cyclic-interlocking/cycle-flower.neu \
  --approval "$reviewed_confirmation" > cycle-reference.json
node integrations/atproto/score-share.mjs inspect \
  --service http://localhost:2583 --reference cycle-reference.json
node integrations/atproto/score-share.mjs remix \
  --service http://localhost:2583 --reference cycle-reference.json \
  --title 'Cycle Flower' --output cycle-remix
```

If a second publisher changes the repository while you're reviewing a plan,
prepare it again. An approved write creates the revision and updates the
pointer in one compare-and-swap operation. If the response was interrupted,
retry with the same plan and revision key. The client checks the stored record
before writing again. [Repository writes](https://github.com/bluesky-social/atproto/blob/main/lexicons/com/atproto/repo/applyWrites.json)

The remix directory contains `score.neu`, `origin.json`, `revision.json`, and
an offline `index.html`. The page shows the revision URI and CID, the source digest, and
recorded musical facts. A remix starts from a checked local copy. If you
publish it in a new composition, pass `--remix-of cycle-remix/origin.json` to
`preview-program` or `preview`. When you update the original composition, use `--parent` with the
currently selected revision's strong reference. Download and inspect don't
compile the source or load assets.

## Include a checked bundle or an audio preview

A checked bundle gives the reader the locked project and its selected assets.
Use `neume project bundle inspect` to review the archive and its host
requirements. Check that you're allowed to share everything in it before
selecting its license. The bundle owner rechecks its contents and the digest
of its source. That digest must match the revision you're sharing.

```console
cargo run --locked -p neume-atproto -- attach-bundle cycle-revision.json \
  flower.neume-bundle --license MIT > with-bundle.json
cargo run --locked -p neume-atproto -- render-preview with-bundle.json \
  examples/book/cyclic-interlocking/cycle-flower.neu --output preview.wav \
  --seconds 4 --license MIT > with-bundle-and-preview.json
```

You can run either command by itself on a source-only draft. `render-preview`
uses the stock Neume offline renderer to produce up to 30 seconds of 48 kHz
stereo PCM from the exact selected source. That preview uses the source-only
assembly. For a session without an arrangement, it starts from the first
scene. The record names the render profile, frame count, source digest, and
exact WAV digest. It identifies the bundle separately by its archive digest
and the bundle owner's complete-input witness. [Project bundles](../../book/src/reference/project-bundles.md)

Use the revised JSON and pass `--bundle flower.neume-bundle` and
`--audio-preview preview.wav` to `prepare` and `publish` for the files you
selected. Review the updated record and its license fields. Along with the
main confirmation, pass each selected attachment's `sha256` as
`--bundle-approval` or `--audio-preview-approval` when you publish.

The reader fetches the score first. To get selected attachments, pass
`--include-bundle` or `--include-audio-preview` to `remix`. The saved page
links to the WAV when you requested it. Before unpacking a downloaded bundle,
recheck the archive with its owner through `verify-attachment`. You can use
that command with `--kind audio-preview` to recheck the WAV too.

```console
cargo run --locked -p neume-atproto -- verify-attachment \
  cycle-remix/revision.json cycle-remix/project.neume-bundle --kind bundle
```

## Browse verified compositions

`DiscoveryIndex` takes a verified feed or a complete backfill. It indexes the
selected revisions by author, cycle groups, tuning, realization package, and
remix origin. It checks content hashes before adding records. You can give it
a block list when you browse. A sequence gap stops the update until you reload
an authoritative snapshot. An account deactivation or record deletion removes
its entries from the view. Feed signature and relay verification belong to the
caller. The index can save and restore its local checkpoint. [AT Protocol sync](https://atproto.com/specs/sync)

## Prepare a track handoff

The music adapters produce reviewable payloads. Each action has its own
account and approval. `blueskyCard` sets the external link to your revision
page. It can carry a separate strong reference to the record behind the page.
`plyrUpload` prepares a public track with an approved audio-file digest and
explicit original-download permission. `tealPlay` needs an opted-in playback
observation and keeps the actual playback URL. A render, preview, or session
start supplies no listening observation. The local Teal rule requires at
least 30 seconds or half the track, whichever is shorter, and supplies a
stable retry key to the recorder.

`schemaPins` names the authority and observed CID of each service definition.
Use `pinnedLexicon` to check a retrieved schema record before using it in
`validateServicePayload`. The Docker test writes the Bluesky card and Teal
listening records to the test PDS. The plyr.fm check compares the proposed
upload fields and audio digest without sending the file. Rocksky and
indiemusi have schema pins for inspection. For the tested scope of each
adapter, see the [service compatibility issue](https://github.com/neume-lang/neume/issues/39).

## Run the conformance checks

From the repository root, run the tests against the unchanged book scores.
The collaboration test writes an inline program, edits its tempo from a
second account, and publishes a remix with a separate JSON document.
Set `NEUME_ATPROTO_BIN` and `NEUME_CLI_BIN` to reuse prebuilt tools.
The final command needs a running Docker daemon. It builds a pinned image,
starts the upstream test PDS and PLC directory, and runs the client against
an ephemeral loopback port. The container is removed when the test ends.
If you're changing the test server, you can install dev dependencies and
run `npm run test:pds --prefix integrations/atproto` for the same tests with
an ephemeral PDS in the host process. The host server requires Node 22.22.3
or later in the 22 series, Node 24.11.1 or later in the 24 series, or Node
25.1.0 or later.

```console
cargo test --locked -p neume-atproto
npm ci --omit=dev --prefix integrations/atproto
npm test --prefix integrations/atproto
integrations/atproto/test-docker.sh
```
