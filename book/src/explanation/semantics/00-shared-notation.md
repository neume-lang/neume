# Shared notation

The tables define the symbols and judgement forms used in the semantics.

## Syntactic categories

| Symbol | Category |
| --- | --- |
| $\mathsf{Expr}$ | The expression non-terminal of the surface grammar. |
| $\mathsf{Stmt}$ | The statement non-terminal. |
| $\mathsf{Program}$ | The top-level program (a sequence of statements). |
| $\mathsf{Pattern}$ | Pattern expressions (mini-strings, sequences, stacks, pipes). |
| $\mathsf{Transform}$ | One-way musical transform expressions. |
| $\mathsf{Mini}$ | Mini-notation strings. |
| $\mathsf{Sort}$ | Sort expressions (the RHS of `:` in `record` declarations). |
| $\mathsf{Value}$ | Runtime values. |
| $\mathsf{Env}$ | Environments (name $\to$ Value). |
| $\mathsf{Ctx}$ | Typing contexts (name $\to$ Type). |
| $\mathsf{Theta}$ ($\Theta$) | Theory contexts (axis $\to$ recipe binding). |

Use `\mathsf` for syntactic categories. Bold symbols name semantic
carriers or mathematical categories, as specified in the table.

## Semantic carriers and categorical notation

| Symbol | Meaning |
| --- | --- |
| $\mathbf{Set}$ | The category of sets. |
| $\mathbf{Sch}$ | Panproto schemas and the migrations that the pinned Panproto implementation can compose. A particular schema value is not itself a proof of a category. |
| $\mathbf{CwF}$ | The mathematical category-with-families setting used to explain dependent interpretation; Neume does not claim a complete CwF implementation. |
| $\mathbf{Lens}$ | The mathematical category of lawful asymmetric lenses. A bridge belongs here only within the scope of its registered law evidence. |
| $\mathsf{Pat}$ | The carrier of finite patterns. Its checked sequential and parallel operations are described below; no pattern category is assumed. |
| $\mathsf{Genre}$ | The carrier of genre records. Composition uses a merge algebra indexed by conflict policy. |
| $\mathsf{Bundle}$ | The carrier of recipe bundles. The current section/merge algebra does not establish a category or a fibration over genres. |
| $\mathsf{Tick}$ | The additive monoid of integer tick offsets. |

## Judgement forms

| Judgement | Reading |
| --- | --- |
| $\Gamma \vdash e : \tau$ | "Under typing context $\Gamma$, expression $e$ has type $\tau$." |
| $\Theta \vdash s\,\mathsf{stmt}$ | "Under theory context $\Theta$, statement $s$ is well-formed." |
| $\Theta \vdash S\,\mathsf{sort}$ | "Under $\Theta$, sort expression $S$ denotes a valid sort." |
| $\Gamma \vdash \mathsf{transform}\,T : A \to B$ | "Transform $T$ has source sort $A$ and target sort $B$." |
| $\Gamma \vdash e \equiv e' : \tau$ | "Expressions $e$ and $e'$ are observationally equivalent at type $\tau$." |

Inference rules are written as

$$
\dfrac{
  \Gamma \vdash e_1 : \tau_1 \quad \Gamma, x : \tau_1 \vdash e_2 : \tau_2
}{
  \Gamma \vdash \mathsf{let}\,x = e_1\,\mathsf{in}\,e_2 : \tau_2
} \quad (\text{let})
$$

with the rule name in parentheses.

## Denotation brackets

The denotation function is written $\llbracket \cdot \rrbracket$ and is type-indexed by what it denotes:

| Function | Signature |
| --- | --- |
| $\llbracket e \rrbracket\,\rho$ | The value of expression $e$ in environment $\rho$. |
| $\llbracket s \rrbracket : \mathsf{Env} \to \mathsf{Env}$ | The statement-level interpretation. |
| $\llbracket P \rrbracket$ | The top-level program interpretation. |
| $\llbracket M \rrbracket$ | The mini-notation interpretation (a `Pattern<MidiEvent>`). |
| $\llbracket T \rrbracket$ | The transform interpretation (a one-way function or typed transform term). |

When the function's index is clear from context, the bracketed expression's syntactic class disambiguates.

## Domains

We work in CPO (chain-complete partial orders) where appropriate; partiality is represented by lifting:

$$
D_\bot = D \cup \{\bot\}.
$$

The bottom element $\bot$ denotes *undefined* (typically the result of a failed parse, a failed schedule, or a missing recipe lookup).

## Environment operations

For typing contexts:

- $\Gamma, x : \tau$ extends $\Gamma$ with the binding $x : \tau$.
- $\Gamma(x)$ looks up $x$ in $\Gamma$; undefined when $x$ is not bound.
- $\emptyset$ is the empty context.

For value environments:

- $\rho[x \mapsto v]$ extends $\rho$ with the binding $x \mapsto v$.
- $\rho(x)$ looks up $x$ in $\rho$.

## Tick arithmetic

A *tick* is an integer (the unit of musical time). $\mathsf{Tick} = \mathbb{Z}$. The PPQ constant (ticks per quarter note) is global to a program; the default is 480.

$\mathrm{BAR}$ is the number of ticks per bar at the program's meter:

$$
\mathrm{BAR} = \mathrm{PPQ} \cdot \frac{4 \cdot \mathrm{meter\_numerator}}{\mathrm{meter\_denominator}}.
$$

At the default meter 4/4, $\mathrm{BAR} = 4 \cdot \mathrm{PPQ} = 1920$.

## Event tuples

A MIDI event is a tuple:

$$
\mathsf{MidiEvent} = \mathsf{Tick} \times \mathsf{Tick} \times \mathsf{Pitch} \times \mathsf{Vel} \times \mathsf{Channel}
$$

where

- $\mathsf{Pitch} = \{0, 1, \ldots, 127\}$.
- $\mathsf{Vel} = \{1, 2, \ldots, 127\}$ for validated note-on events.
- $\mathsf{Channel} = \{0, 1, \ldots, 15\}$.

A pattern is a finite list:

$$
\mathsf{Pattern}\,\mathsf{MidiEvent} = [\mathsf{MidiEvent}]
$$

with a *span* (total duration in ticks). Two patterns of the same span and identical event lists are equal.

## Conventions for diagrams

Commutative diagrams use `\begin{CD}` blocks:

$$
\begin{aligned}
&\mathbf{Sch}_{\mathrm{neume}} \xrightarrow{\mathsf{get}} \mathbf{Sch}_{\mathrm{lily}} \\
&\quad\downarrow\mathsf{put} \\
&\mathbf{Sch}_{\mathrm{neume}}
\end{aligned}
$$

When a diagram involves a lens, the get and put arrows go between the same two objects (in opposite directions); we render them on adjacent lines for clarity.

## See also

- Each subsequent semantics chapter references this one for shared symbols.
- [Reference: grammar](../../reference/grammar.md) for the concrete surface that the symbols here paraphrase.
