# Surface syntax and grammar

## Surface syntax

A `.neu` source file is a sequence of statements:

$$
\mathsf{Program} ::= [\mathsf{Stmt}]
$$

The following fragment covers the original statement forms.

$$
\begin{aligned}
\mathsf{Stmt} ::=\ & \mathsf{Directive} \mid \mathsf{ClickDecl} \mid \mathsf{CountInDecl} \mid \mathsf{TheoryDecl} \\
                  & \mid \mathsf{BusDecl} \mid \mathsf{VoiceDecl} \mid \mathsf{SectionDecl} \mid \mathsf{LoopDecl} \\
                  & \mid \mathsf{LetDecl} \mid \mathsf{ImportDecl} \mid \mathsf{ExportDecl} \mid \mathsf{ModuleDecl} \\
                  & \mid \mathsf{RecordDecl} \mid \mathsf{TransformDecl} \mid \mathsf{MacroDecl} \mid \mathsf{ModDecl} \\
                  & \mid \mathsf{SendDecl} \mid \mathsf{SendRoute} \mid \mathsf{GroupDecl} \mid \mathsf{ParamMapping} \\
                  & \mid \mathsf{SceneDecl} \mid \mathsf{DeviceDecl} \mid \mathsf{CueDecl} \mid \mathsf{OnCueDecl} \\
                  & \mid \mathsf{ConstraintDecl} \mid \mathsf{AlbumDecl} \mid \mathsf{TempoEvent} \\
                  & \mid \mathsf{InputDecl} \mid \mathsf{RouteDecl} \mid \mathsf{MidiClockDecl} \\
                  & \mid \mathsf{ImprovDecl} \mid \mathsf{MappingDecl} \mid \mathsf{SurfaceDecl} \mid \mathsf{ZoomBlock} \mid \mathsf{HookDecl}
\end{aligned}
$$

The full grammar adds typed definitions, signatures and module
applications, effect and lens law checks, and performance-route blocks.
A route block can delimit a CV calibration or a MIDI CC and specify
when the gesture runs.
[Grammar reference](../../reference/grammar.md) ·
[Worked scores](../../how-to/worked-language-examples.md)

Precedence determines how the parser groups expressions.
[Expression reference](../../reference/expressions.md)

$$
\begin{aligned}
\mathsf{Expr} ::=\ & \mathsf{Atom} \\
                  & \mid \mathsf{Expr}\,\mathsf{Op}\,\mathsf{Expr} \\
                  & \mid \mathsf{Expr}\,(\mathsf{Args}) \\
                  & \mid \mathsf{Expr}\,.\mathsf{Ident} \\
                  & \mid \mathsf{Expr}\,[\mathsf{Expr}] \\
                  & \mid \mathsf{If}\,\mathsf{Expr}\,\mathsf{Then}\,\mathsf{Expr}\,\mathsf{Else}\,\mathsf{Expr} \\
                  & \mid \mathsf{Let}\,\mathsf{Ident}\,=\,\mathsf{Expr}\,\mathsf{In}\,\mathsf{Expr} \\
                  & \mid \mathsf{Match}\,\mathsf{Expr}\,\mathsf{With}\,[\mathsf{MatchArm}] \\
                  & \mid \mathsf{Do}\,[\mathsf{DoStmt}]
\end{aligned}
$$

The atomic forms in this fragment are

$$
\mathsf{Atom} ::= \mathsf{Lit} \mid \mathsf{Ident} \mid \mathsf{QualifiedIdent} \mid \mathsf{Symbol} \mid \mathsf{Mini} \mid \mathsf{List} \mid \mathsf{Tuple} \mid \mathsf{Record}
$$

Mini-notation strings are atomic at the expression level but have their own sub-grammar; see [Patterns and events](./05-patterns.md).

## Abstract syntax

The walker at [`crates/neume-dsl/src/walk.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/walk.rs) produces a `Program` of `Stmt` values. Several surface forms can share an AST node. For instance, a voice with a named bus becomes a `VoiceDecl`.

```text
Stmt::VoiceDecl {
    name: Ident,
    bus: Ident,
    body: Expr,
}
```

The full abstract syntax lives in [`crates/neume-dsl/src/ast.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/ast.rs).

## Semantic domain

The denotation of surface syntax is the typed abstract syntax tree
consumed by the later interpretation stages.

Strictly: $\llbracket \cdot \rrbracket_{\mathsf{syn}} : \mathsf{SourceText} \to \mathsf{Program}$ where $\mathsf{Program}$ is the AST type. This is a partial function; ill-formed source yields $\bot$ (a `WalkError`).

## Interpretation

The interpretation function is implemented by the tree-sitter parser plus the walker:

$$
\llbracket \cdot \rrbracket_{\mathsf{syn}}(s) =
\begin{cases}
\mathsf{walk}(\mathsf{ts\_parse}(s)) & \text{if both succeed} \\
\bot & \text{otherwise}
\end{cases}
$$

`ts_parse(s)` is the tree-sitter parser at [`crates/neume-grammar/`](https://github.com/neume-lang/neume/tree/main/crates/neume-grammar); `walk` is the AST walker. Both are total over their respective inputs (they always return a result), but they may return error variants ($\bot$) for inputs that violate the grammar or the post-parse well-formedness checks.

## Soundness

The walker's output is grammatically faithful: every parsed `Program` value can be unparsed back to a source string that re-parses to the same `Program` (modulo whitespace). The unparser at [`crates/neume-dsl/src/unparse.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/unparse.rs) and the proptest harness at [`crates/neume-dsl/tests/round_trip.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/tests/round_trip.rs) verify the round-trip property:

$$
\forall P \in \mathsf{Program}.\ \llbracket \mathsf{unparse}(P) \rrbracket_{\mathsf{syn}} = P.
$$

Tree-sitter can recover a partial parse tree and mark broken regions
with `ERROR` nodes. The walker reports those regions through
`WalkError::SyntaxError { byte, snippet }`.

## What is intentionally not modelled

- **Layout-sensitive comments**: tree-sitter's `extras` mechanism absorbs comments transparently. The abstract syntax loses comment positions. Comments are not part of $\llbracket P \rrbracket$ and are not round-trippable through the canonical unparser because the AST does not carry them as decorations.
- **External-scanner internal state**: the indent / dedent / newline state machine is part of the parser but not part of the AST; the walker reads only the typed tree.
- **Whitespace variation**: leading / trailing whitespace and the exact column position of operators are not part of $\llbracket P \rrbracket$.

## See also

- [Reference: grammar](../../reference/grammar.md) for the concrete BNF.
- Implementation: [`crates/neume-grammar/grammar.js`](https://github.com/neume-lang/neume/blob/main/crates/neume-grammar/grammar.js) and [`crates/neume-dsl/src/walk.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/walk.rs).
- Next: [Semantic domains](./02-domains.md).
