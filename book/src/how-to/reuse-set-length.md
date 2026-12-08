# Reuse a set length across arrangements

Give two arrangements the same way to ask how many times a phrase
enters. The `SetLength` signature specifies a copy count and a function
for extending it. `Rehearsal` supplies two copies. `Extend` applies the
extension rule to any module with that signature.

```neume
{{#include ../../../examples/small/structure/typed_variations.neu}}
```

The lead reads `Tonight.copies` from the resulting module. The
second part uses `add_entrance` on a record with its own count and a
rehearsal label. Its open row carries the label through the count change.
Both parts start with four entries. Change `add_break(n: Integer)` in
`Rehearsal` to `n + 1`. The lead ends a bar earlier and the second
part plays its fourth entrance alone.

Make a rehearsal copy before changing the phrase counts.

```console
cp examples/small/structure/typed_variations.neu set.neu
neume check --types set.neu
neume play set.neu --no-loop --output set.wav --seconds 10
```

Try changing `copies = short_set` to `copies = 'two'`. The type
check points to the member that must satisfy `SetLength`. Replace
the string with `?count` to see the integer goal and its available
bindings in the draft.

## Share the length rule

Move `signature SetLength`, `module Rehearsal`, and `module Extend`
from the rehearsal copy into a sibling file named
`rehearsal-length.neu`. Add this export line to that file.

```neume
export SetLength, Rehearsal, Extend
```

Add `import 'rehearsal-length'` at the top of `set.neu`. Leave
`module Tonight = Extend(Rehearsal)` and the voices in `set.neu`. Run
the same type check and render to hear the original phrase counts.
Other scores can import the signature and give `Extend` their own
source module.

[Typed definitions](../reference/typed-definitions.md) ·
[Launch clips in the TUI](../tutorials/05-tui-tour.md)
