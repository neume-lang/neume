# Genre merge algebra

`neume genres compose techno dub` combines registered genres with a default-mediated merge. The result keeps equal values, fills default-valued fields from either side, recursively merges records, and preserves the encounter order of list-valued preferences.

`DefaultMediatedMerge` checks that the default yields on either side and
that equal inputs are idempotent. Additional finite tests use the closed,
fixed-shape feature carrier and `take_right` to check associativity and
the two-sided identity. Those checks concern the merge operation. A
categorical pushout would require a cocone and its universal property.

## The checked laws

Write the merge as $x \star y$ and the feature default as $e$. The checked equations are:

$$
\begin{aligned}
e \star x &= x, \\
x \star e &= x, \\
(x \star y) \star z &= x \star (y \star z).
\end{aligned}
$$

The implementation also preserves equal inputs:

$$
x \star x = x.
$$

The operation is not commutative. Scalar conflicts use the later value under `take_right`, and array merging preserves first encounter order.

`fixed_shape_merge_satisfies_monoid_laws_on_declared_bounded_carrier` in
`crates/neume-genres/src/compose.rs`. It uses
`neume_cat::laws::check_monoid_model` to enumerate every assignment over a
finite, merge-closed `PitchFeatures` carrier. The carrier varies scalar names
and ordered tag arrays, so the model exercises recursive record merging,
default mediation, right-biased scalar conflicts, and ordered deduplicating
array union. The test separately checks idempotence for every carrier element.
This is exhaustive evidence for that supplied finite carrier, not
certification of arbitrary values.

An arbitrary `serde_json::Value` can change type at a path, from an
object in one operand to a number in the other. The tested carrier holds
each field's type fixed, so the monoid result applies only to that carrier.

## Recursive merge rules

For `merge_value(left, right, default, policy)`:

1. Equal sides keep their shared value.
2. A side equal to `default` yields to the other side.
3. `null` yields to a non-null value.
4. Two objects merge key by key, using the corresponding nested default.
5. Two arrays concatenate with order-preserving deduplication.
6. Every other unequal pair is a scalar conflict handled by the selected policy.

Omitting a policy selects `take_right`.

## Conflict policies

The six built-in policies have precise scalar behavior:

| Policy | Result for unequal `left`, `right` | Scalar laws |
| --- | --- | --- |
| `take_left` | `left` | Associative and idempotent; not commutative. |
| `take_right` | `right` | Associative and idempotent; not commutative. |
| `mean_numeric` | Arithmetic mean | Commutative and idempotent; not associative. Rejects non-numbers. |
| `min_numeric` | Smaller number | Associative, commutative, and idempotent. Rejects non-numbers. |
| `max_numeric` | Larger number | Associative, commutative, and idempotent. Rejects non-numbers. |
| `error` | No value | Keeps equal values and rejects unequal ones, so it is an idempotent partial operation rather than a total monoid. |

These laws describe the scalar resolver itself. The recursive merge adds ordered array union, so choosing a commutative numeric resolver does not make arbitrary feature documents commutative. Custom registered policies provide their own callback and carry no law guarantee unless their owner supplies one.

## Refinement order

`compose_genres` first expands each named genre's transitive `refines` closure.
It deduplicates that flattened sequence in encounter order, then folds the
default-mediated merge from left to right. Under `take_right`, later
refinements override earlier scalar choices while retaining non-conflicting
fields and ordered preferences.

This is why the operation's order is visible and intentional:

```text
neume genres compose techno dub
neume genres compose dub techno
```

The two commands may differ when both genres provide unequal non-default scalar values.

## CLI

```text
neume genres compose techno dub
neume genres compose techno dub --policy take_left
neume genres compose techno dub --policy error
neume genres compose techno dub --name techno-dub
```

The command prints a transient `Genre` as JSON. It does not mutate the built-in registry.

## Implementation

The public functions live in `crates/neume-genres/src/compose.rs`:

```rust,ignore
pub fn merge<T>(
    left: &T,
    right: &T,
    policy: Option<&str>,
) -> Result<T, ComposeError>
where
    T: Default + Serialize + DeserializeOwned;

pub fn merge_genres(
    left: &Genre,
    right: &Genre,
    name: &str,
    policy: Option<&str>,
) -> Result<Genre, ComposeError>;

pub fn compose_genres(
    names: &[&str],
    result_name: Option<&str>,
    policy: Option<&str>,
) -> Result<Genre, ComposeError>;
```

## See also

- [Reference: genres](../reference/genres.md)
- [How-to: compose genres](../how-to/compose-genres.md)
- [Explanation: recipe sections and merge](./recipe-section-merge.md)
