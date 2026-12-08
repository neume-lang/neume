# Playback highlighting

The TUI highlights the active voices and tokens in its source pane as the
transport runs. Highlighting follows the selected view in Native,
Lilypond, ABC, SuperCollider, Csound, Tidal, and TidalMini.

## In plain terms

The TUI knows two things continuously:

1. The current transport tick.
2. Which events fire at that tick (per voice).

For each firing event, the TUI knows where in the source text that event lives (which byte range). It paints that byte range with a "now playing" colour. The painting updates every 33 ms (the TUI's render rate); the visual effect is the source text flickering in time with the music.

In Tidal mini-notation, each firing event can highlight a specific
occurrence of a token such as `bd`.

## Architecture

```mermaid
flowchart LR
  T[transport tick] --> A[active_voice_names]
  S[schedule] --> A
  A --> M[active_source_spans]
  V[voice spans] --> M
  M --> R[source pane render]
  V --> E[voice_event_spans]
  E --> P[active_event_spans]
  T --> P
  S --> P
  P --> R
```

Two layers of information cross-reference at render time:

- **Active voices**: which voices have an event firing at the current tick. From the schedule + transport.
- **Voice spans**: which byte range in the displayed source corresponds to each voice. Per language view.

Plus, for views with token-level resolution:

- **Voice event spans**: the byte range for each firing event.

The implementations live in [`crates/neume-tui/src/playback_highlight.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-tui/src/playback_highlight.rs) (the cross-reference logic) and [`crates/neume-foreign/src/views/voice_spans.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-foreign/src/views/voice_spans.rs) (the per-language span extractors).

## How spans are extracted

For each language view, a function

```rust,ignore
fn extract_voice_spans_for_language(lang: Language, src: &str) -> Vec<(String, SourceSpan)>
fn extract_voice_event_spans_for_language(lang: Language, src: &str) -> VoiceEventSpans
```

walks the parsed schema of the source and computes per-voice and per-event byte ranges:

- **Neume**: the walker finds each `voice_decl` AST node and reads its start / end byte. For voices whose body is a linear mini-string, the per-event spans come from `linear_event_token_offsets` in [`crates/neume-dsl/src/mini.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/mini.rs): the mini parser already knows the byte offset of each token in the string.
- **SuperCollider**: the walker finds native `Pdef` regions and the sounding values in each `\midinote` sequence.
- **Csound**: the walker groups native score `i` statements by named instrument and highlights pitch p-fields.
- **ABC**: the walker maps each tune to its `T:` title and highlights native note nodes.
- **Lilypond**: the walker finds each `\new Voice = "encoded-label" { music }` block, decodes its voice identity, and reads the music tokens' byte ranges directly.
- **Tidal Cycles**: the walker finds each `p "name" $ s "MINI"` binding, then the per-event spans inside the `"MINI"` string. The implementation in [`crates/neume-foreign/src/views/voice_spans.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-foreign/src/views/voice_spans.rs) uses the Haskell tree-sitter AST + the mini-notation byte offsets.
- **TidalMini**: the whole source is one voice; the per-event spans are the per-token byte offsets in the mini-string.

## Strudel comparison

The strudel-style highlight @roos2023strudel implements the same idea for in-browser Tidal:

- A `withLoc` annotation on every parsed mini-notation token tags it with `[start_byte, end_byte]` source location.
- The location is the sum of (a) the start position of the mini-string literal in the host JavaScript source, computed by acorn during AST traversal, and (b) the position of the token inside the mini-string, computed by the mini-notation peggy parser.
- At playback time, each fired event carries its `loc` field; the editor paints whatever range that points at.

Neume's implementation is functionally identical:

- Each parsed `MidiEvent` could carry an optional `SourceSpan` (see `AnnotatedMidiEvent` in [`crates/neume-core/src/annotated_event.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-core/src/annotated_event.rs)).
- In practice the schedule pass produces `MidiEvent`s without span annotations (the schedule pass is one-way; spans are recovered at render time by `voice_event_spans`).
- The render path looks up each firing event's source span by matching event index against the precomputed `voice_event_spans` table.

The differences from Strudel:

- When switching to Lilypond, playback highlights the corresponding note in
  that view.
- The Haskell parser reads Tidal host expressions such as
  `p "kick" $ fast 2 $ ...`. Playback highlighting follows the event timing
  produced by the transform chain.

## Performance

The render runs at 30 Hz (33 ms budget per frame). Each frame:

1. Read transport tick (atomic load).
2. Walk the schedule's per-voice patterns; find each pattern's currently-firing event by tick comparison. O(V) where V is voice count.
3. Look up the firing event's span in the precomputed `voice_event_spans` table. O(1) per voice.
4. Render the source pane with the active spans highlighted. O(L * cols) where L is the visible line count.

The `voice_event_spans` table is precomputed at reparse time, not per-frame. Reparse runs off the render thread (in response to user save / change), so the per-frame cost is just the schedule walk and the painting.

The schedule walk uses binary search (events sorted by tick within each pattern) so the dominant cost is the paint; on a 30-line source the whole highlight pass is sub-millisecond.

## The R3 invariant

The highlight extractors derive byte spans by walking the parsed schema.
The bridge emitters use the same rule, called R3. A new language view
needs a span extractor over its schema.

## See also

- [Reference: TUI](../reference/tui.md) for the keybinds and modes.
- [Reference: foreign-language bridges](../reference/foreign-languages.md).
- [Explanation: foreign bridges as lenses](./foreign-bridges.md).
- [@roos2023strudel] for the prior art in browser-Tidal.
- Implementation: [`crates/neume-tui/src/playback_highlight.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-tui/src/playback_highlight.rs).
