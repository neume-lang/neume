# Neume language evolution

Neume scores use the `.neu` grammar. Keep common performance edits short:
adjust the pattern, mapping, device route, or parameter where it appears in
the score. Put reusable contracts near the definitions they describe or
package them when several scores share the same setup.

| Concern | Neume design |
| --- | --- |
| Drafts and reusable definitions | Typed holes give the expected type and local names. Structural records and variants let functions accept additional fields or cases. Module signatures describe the values a score or functor expects. |
| Rhythm and tuning | Finite axes name positions and scale degrees. Index maps relate axes, and indexed families attach values to their members. Tabulation and pullback run during preparation. |
| Live controls | Checked handlers turn effect requests into values or prepared controller tables. Instance parameters and ordered stacks let routes share handlers. Scoped instances, explicit forwarding, and masks determine which layer receives a request. |
| Temporary overrides | Computation arguments let a handler choose when to run a section of code. A named elaborator lowers the request at its source site so it can use surrounding handlers. |
| Host code | A foreign handler names a versioned provider attached by the host. Preparation checks the contract and resolves portable values through that provider. |
| Handler checks | Named laws compare two observations. An explicit check chooses a handler or factory and finite inputs. The compiler runs the check before preparing a checked MIDI route. |
| Performance patches | A CC can select a quantized scene and drive several parameter destinations through adjacent routes. Prepare the phrases and control curves from typed definitions before the session starts. |
| Reusable performance macros | A typed step function compiles to a finite table with a row for each gesture, state, and CC value. Route blocks share the table and own independent state. The authored contour and timing maps remain separate from the hardware binding. |
| Compositional lenses | Typed lens values lower to get and put closures using existing record and function core forms. Explicit finite law checks run before route preparation and record the checked domains. |
| Configured kits | A kit maps existing mini-notation stroke keys to installed individual drum presets at preparation time. The synth selects the mapped drum at note-on and uses the General MIDI mapping for keys omitted from the kit. The default kit forms keep their v0.2.0 parse and routing. |
| Calibrated CV | A prepared macro takes the same finite input from a CC or a two-point calibration of a physical capture channel. The grammar extension adds a timing suffix without changing existing immediate routes. |

The scheduler consumes prepared patterns, event schedules, and controller
tables. The audio callback and MIDI input path keep their usual work when the
score uses these abstractions. The CLI, TUI, and embedded hosts share the same
preparation contracts. [Checked effects](../../book/src/reference/checked-effects.md) ·
[Host contracts](../../book/src/reference/integration-contracts.md)

## Maintaining grammar revisions

1. Freeze the parser, scanner, and Tree-sitter headers for each released
   grammar. Use the version of the first release that ships that grammar.
2. Add a hop from the last revision to `HEAD`. A breaking form gets a
   feature collector keyed to source-tree nodes and edits against byte
   spans. When an edit depends on intent, report its location and the
   available replacements. For an extension, add probes that preserve the
   meaning of older scores.
3. Parse before each hop with its source parser and after it with its target
   parser. Collect independent edits before applying them. Refuse
   overlapping edits or spans that cut UTF-8 characters.
4. Run `neume migrate --check` and the migration tests. The check compares
   named grammar rules as Panproto schema vertices and checks coverage for
   removed rules. Add explicit probes for changes inside retained rules.
   Compare compiled identities or musical events for rewrites intended to
   preserve behavior.
5. Migrate the repository's scores, update the language reference, and
   prepare a compatible release. At release, freeze the open grammar under
   the new revision and start the next hop there.

The v0.1.0 parser is frozen at Neume commit `872bc581`, before guarded
match syntax. The v0.2.0 snapshot includes the typed forms and live routes
listed above. The hop from v0.1.0 to v0.2.0 preserves bytes and checks the
parse trees and typed definitions of representative scores.
[Source migration](../../book/src/how-to/migrate-source.md)
