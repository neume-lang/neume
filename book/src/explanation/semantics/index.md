# Denotational semantics

The semantics assign a mathematical value to each Neume expression and
statement. The program's meaning comes from composing those
interpretations.

## In plain terms

For example, a pattern denotes ordered events and a span. Appending two
patterns shifts the second pattern's events by the first pattern's span.

## Skeleton

Every chapter follows the same six sections:

1. **Surface syntax**: the textual form the user writes, paraphrased into a BNF-style grammar.
2. **Abstract syntax**: the typed AST the walker produces.
3. **Semantic domain**: the mathematical object the semantics maps into.
4. **Interpretation**: the semantic function `$\llbracket \cdot \rrbracket$` and its inductive definition.
5. **Soundness**: the theorems the implementation establishes (typing preservation, semantic invariants, observable equivalences) and the property-test harness that witnesses them.
6. **What is intentionally not modelled**: the corners of the surface that the semantics does not yet cover or deliberately leaves to the implementation.

## Chapter map

| Chapter | Covers |
| --- | --- |
| [Shared notation](./00-shared-notation.md) | Symbols, conventions, judgement forms used across every chapter. |
| [Surface syntax and grammar](./01-syntax.md) | The lexical structure and grammar of `.neu` source. |
| [Semantic domains](./02-domains.md) | The categories and types every interpretation lands in: $\mathbf{Sch}$, $\mathbf{Pat}$, $\mathbf{Lens}$, $\mathbf{Tick}$, $\mathbf{Vel}$. |
| [Expressions](./03-expressions.md) | $\llbracket e \rrbracket\,\rho : \mathsf{Value}$ for every expression form. |
| [Statements](./04-statements.md) | $\llbracket s \rrbracket : \mathsf{Env} \to \mathsf{Env}$ for top-level declarations. |
| [Patterns and events](./05-patterns.md) | The pattern type and the mini-notation semantics. |
| [Transforms, lenses, and round-trip evidence](./06-transforms-and-optics.md) | One-way pattern transforms, certified structural optics, and the GetPut / PutGet / PutPut laws for genuine lenses. |
| [Effect terms and handlers](./07-effects.md) | The nine-family effect signature, free-monad-shaped term, handlers, and current law-evidence boundary. |
| [Schedule and transport](./08-schedule.md) | The semantics of `>>`, `||`, `repeat`, `rest`, `strip`, `fade_in/out`. |
| [Cross-language bridges](./09-bridges.md) | Partial semantic lenses indexed by language and musical capability. |
| [History and three-way merge](./10-history.md) | Delegated three-way schema merge and the evidence still required for a categorical pushout claim. |

## Conventions

KaTeX is enabled. Mathematical conventions:

- `$\mathsf{X}$` for syntactic categories (`$\mathsf{Expr}$`, `$\mathsf{Stmt}$`, `$\mathsf{Pattern}$`).
- `$\mathbf{X}$` for categorical objects (`$\mathbf{Sch}$`, `$\mathbf{Lens}$`, `$\mathbf{CwF}$`).
- `$\llbracket e \rrbracket\,\rho$` for the denotation of `$e$` in environment `$\rho$`.
- `$\Gamma \vdash e : \tau$` for the typing judgement.
- $\dfrac{\text{premises}}{\text{conclusion}} \quad (\text{rule-name})$ for inference rules.
- $\bot$ for bottom (undefined denotation).
- Greek for environments and contexts: $\rho$ for value environments, $\Gamma$ for typing contexts, $\Theta$ for theory contexts.

Pandoc citation syntax (rendered by `mdbook-bib`): `@author2020short` parenthesizes as `(Author 2020)`.

## Where this connects to the rest of the book

- The [Tutorials](../../tutorials/index.md) walk through the surface in worked examples; the semantics here makes the surface formal.
- The [How-to guides](../../how-to/index.md) are recipes; the semantics tells you what is necessarily true regardless of the recipe.
- The [Reference](../../reference/index.md) enumerates the surface; the semantics gives the meaning.
- The [Explanation prose chapters](../index.md) gloss the design decisions; the semantics gives the mathematics they implement.

## Status

Read the chapter for the contract checked by the current implementation.
Update it when an interpretation rule changes.
