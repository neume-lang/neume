# Expressions

The denotation of an expression is a value computed in an environment.

$$
\llbracket \cdot \rrbracket : \mathsf{Expr} \to \mathsf{Env} \to \mathsf{Value}.
$$

## Surface and abstract syntax

The surface is in [Reference: expressions](../../reference/expressions.md). The abstract syntax follows the surface one-to-one; `Expr` is a tagged enum at [`crates/neume-dsl/src/ast.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-dsl/src/ast.rs).

## Semantic domain

Expressions denote `Value` values. The full `Value` lattice is in [Semantic domains](./02-domains.md).

## Interpretation

We define $\llbracket e \rrbracket\,\rho$ by structural induction on $e$. We write $\rho$ for an environment, $\rho[x \mapsto v]$ for environment extension.

### Atoms

$$
\begin{aligned}
\llbracket \mathsf{Lit}(n) \rrbracket\,\rho &= \mathsf{Int}(n) \quad (n \in \mathbb{Z})\\
\llbracket \mathsf{Lit}(f) \rrbracket\,\rho &= \mathsf{Float}(f) \quad (f \in \mathbb{R})\\
\llbracket \mathsf{Lit}(s) \rrbracket\,\rho &= \mathsf{String}(s)\\
\llbracket \mathsf{Mini}(m) \rrbracket\,\rho &= \mathsf{Pattern}(\llbracket m \rrbracket_{\mathsf{mini}})\\
\llbracket \mathsf{Ident}(x) \rrbracket\,\rho &= \rho(x) \quad (\bot \text{ if undefined})\\
\llbracket \mathsf{Symbol}(s) \rrbracket\,\rho &= \mathsf{Symbol}(s)\\
\llbracket \mathsf{List}([e_1, \ldots, e_n]) \rrbracket\,\rho &= \mathsf{List}([\llbracket e_1 \rrbracket\,\rho, \ldots, \llbracket e_n \rrbracket\,\rho])\\
\llbracket \mathsf{Tuple}((e_1, \ldots, e_n)) \rrbracket\,\rho &= \mathsf{Tuple}([\llbracket e_1 \rrbracket\,\rho, \ldots, \llbracket e_n \rrbracket\,\rho])\\
\llbracket \mathsf{Record}(\mathsf{Name}, \{f_i = e_i\}_i) \rrbracket\,\rho &= \mathsf{Record}(\mathsf{Name}, \{f_i \mapsto \llbracket e_i \rrbracket\,\rho\})
\end{aligned}
$$

### Binary operators

$$
\llbracket e_1\,\mathsf{op}\,e_2 \rrbracket\,\rho = \mathsf{op}^{\sharp}(\llbracket e_1 \rrbracket\,\rho, \llbracket e_2 \rrbracket\,\rho)
$$

where $\mathsf{op}^{\sharp}$ is the value-level operator. Specifically:

| $\mathsf{op}$ | $\mathsf{op}^{\sharp}$ |
| --- | --- |
| `+`, `-`, `*`, `/` | Numeric arithmetic with type promotion (Int → Float on mixed). |
| `==`, `!=` | Structural equality. |
| `<`, `<=`, `>`, `>=` | Numeric ordering. |
| `&&`, `\|\|` | Short-circuit boolean. |
| `>>` | Pattern sequential composition (see [Patterns and events](./05-patterns.md)). |
| `\|\|` (on patterns) | Pattern parallel stack. |
| `\|>` | Transform application: $\llbracket p\,\|>\,\ell \rrbracket\,\rho = \mathsf{apply}(\llbracket \ell \rrbracket\,\rho, \llbracket p \rrbracket\,\rho)$. |

The grammar's `||` operator is overloaded: between two boolean expressions it is boolean OR; between two patterns it is parallel stack. The type-directed dispatch happens in the walker; we treat them as separate operators at this level.

### Conditional

$$
\llbracket \mathsf{If}\,c\,\mathsf{Then}\,e_1\,\mathsf{Else}\,e_2 \rrbracket\,\rho =
\begin{cases}
\llbracket e_1 \rrbracket\,\rho & \text{if } \llbracket c \rrbracket\,\rho = \mathsf{Bool}(T) \\
\llbracket e_2 \rrbracket\,\rho & \text{if } \llbracket c \rrbracket\,\rho = \mathsf{Bool}(F) \\
\bot & \text{otherwise}.
\end{cases}
$$

### Let

$$
\llbracket \mathsf{Let}\,x = e_1\,\mathsf{In}\,e_2 \rrbracket\,\rho = \llbracket e_2 \rrbracket\,\rho[x \mapsto \llbracket e_1 \rrbracket\,\rho].
$$

### Function call

$$
\llbracket f(e_1, \ldots, e_n) \rrbracket\,\rho =
\begin{cases}
\llbracket b \rrbracket\,\rho_c[x_1 \mapsto v_1, \ldots, x_n \mapsto v_n] & \text{if } \llbracket f \rrbracket\,\rho = \mathsf{Closure}(\rho_c, \lambda (x_1, \ldots, x_n).\,b) \\
\mathsf{builtin}_f(v_1, \ldots, v_n) & \text{if } f \text{ is a built-in name} \\
\bot & \text{otherwise}
\end{cases}
$$

where $v_i = \llbracket e_i \rrbracket\,\rho$. Built-in names cover the transform registry (`humanize`, `swing`, ...), the modulator constructors (`lfo`, `env`, `cc`), and helpers like `repeat` and `rest`. A `fn` closes over the names
in scope where it is defined. A call can use the returned closure as
its callee. Elaboration checks which argument and result types the
closure admits, including requests in its effect row.
[First-class functions](../../reference/typed-definitions.md#first-class-functions)

### Field and index

$$
\begin{aligned}
\llbracket e.f \rrbracket\,\rho &=
\begin{cases}
v & \text{if } \llbracket e \rrbracket\,\rho = \mathsf{Record}(\_, \{f \mapsto v, \ldots\}) \\
\bot & \text{otherwise}
\end{cases} \\
\llbracket e[i] \rrbracket\,\rho &=
\begin{cases}
v_i & \text{if } \llbracket e \rrbracket\,\rho = \mathsf{List}([v_0, \ldots, v_{n-1}]) \land 0 \le i < n \\
\bot & \text{otherwise}
\end{cases}
\end{aligned}
$$

### Match

$$
\llbracket \mathsf{Match}\,e\,\mathsf{With}\,[p_i \to b_i] \rrbracket\,\rho = \llbracket b_j \rrbracket\,\rho'
$$

Choose the first pattern that matches and whose guard, when present,
evaluates to true. The guard and body use the environment extended with
the pattern's bindings. The pure evaluator returns an error when no arm
matches. The type checker requires exhaustive cases for checked variants.
Record and tuple patterns also supply the bindings in a destructuring
`let`. A destructuring `let` evaluates its source once.
[Typed choices in a phrase](../../how-to/arrange-typed-phrases.md)

### Do-block

$$
\llbracket \mathsf{Do}\,[\sigma_1, \ldots, \sigma_n] \rrbracket\,\rho = \mathsf{run}_{\mathsf{do}}(\rho, [\sigma_1, \ldots, \sigma_n])
$$

where $\mathsf{run}_{\mathsf{do}}$ threads an environment through the do-block, evaluating each statement in order. `let` extends the environment; `yield` accumulates a value into the do-block's output sequence; bare expressions evaluate for their effect (or for their value, in the kernel-monad case).

### Effect operations

$$
\begin{aligned}
\llbracket \mathsf{perform}\,o(e_1, \ldots, e_n) \rrbracket\,\rho &= \mathsf{Term}(\mathsf{Perform}(o, [\llbracket e_i \rrbracket\,\rho])) \\
\llbracket \mathsf{branch}\,t\,e \rrbracket\,\rho &= \mathsf{Term}(\mathsf{Branch}(t, \llbracket e \rrbracket\,\rho)) \\
\llbracket \mathsf{commit}\,t \rrbracket\,\rho &= \mathsf{Term}(\mathsf{Commit}(t))
\end{aligned}
$$

Effect expressions denote `Term` values; their full semantics is in [Effect monad](./07-effects.md).

### Modulator constructors

$$
\begin{aligned}
\llbracket \mathsf{lfo}(\mathsf{rate}=r, \mathsf{depth}=d, \mathsf{center}=c, \mathsf{shape}=s) \rrbracket\,\rho &= \mathsf{Evaluator}(\mathsf{Lfo}(r, d, c, s)) \\
\llbracket \mathsf{env}(\mathsf{attack}=a, \ldots) \rrbracket\,\rho &= \mathsf{Evaluator}(\mathsf{Env}(\ldots)) \\
\llbracket \mathsf{cc}(n) \rrbracket\,\rho &= \mathsf{Evaluator}(\mathsf{Cc}(n))
\end{aligned}
$$

The `Evaluator` value is a parameter-stream generator; it lives in [`crates/neume-live/src/param_runtime.rs`](https://github.com/neume-lang/neume/blob/main/crates/neume-live/src/param_runtime.rs).

### Mini-notation atom

$$
\llbracket \mathsf{Mini}(s) \rrbracket\,\rho = \mathsf{Pattern}(\llbracket s \rrbracket_{\mathsf{mini}})
$$

where $\llbracket \cdot \rrbracket_{\mathsf{mini}} : \mathsf{Mini} \to \mathsf{Pattern}\,\mathsf{MidiEvent}$ is the mini-notation interpretation defined in [Patterns and events](./05-patterns.md).

## Typing

The walker checks $\Gamma \vdash e : \tau$ in the parse-to-AST pass
using Hindley-Milner-style rules.

$$
\dfrac{\Gamma(x) = \tau}{\Gamma \vdash x : \tau} \quad (\text{var})
$$

$$
\dfrac{\Gamma \vdash e_1 : \tau_1 \quad \Gamma, x : \tau_1 \vdash e_2 : \tau_2}{\Gamma \vdash \mathsf{Let}\,x = e_1\,\mathsf{In}\,e_2 : \tau_2} \quad (\text{let})
$$

$$
\dfrac{\Gamma \vdash p : \mathsf{Pattern} \quad \Gamma \vdash \ell : \mathsf{Transform}}{\Gamma \vdash p\,\|>\,\ell : \mathsf{Pattern}} \quad (\text{pipe})
$$

$$
\dfrac{\Gamma \vdash p_1 : \mathsf{Pattern} \quad \Gamma \vdash p_2 : \mathsf{Pattern}}{\Gamma \vdash p_1 \mathsf{>>} p_2 : \mathsf{Pattern}} \quad (\text{seq})
$$

$$
\dfrac{\Gamma \vdash p_1 : \mathsf{Pattern} \quad \Gamma \vdash p_2 : \mathsf{Pattern}}{\Gamma \vdash p_1 \mathsf{||} p_2 : \mathsf{Pattern}} \quad (\text{stack})
$$

The walker checks the tree's form and builds an AST. Elaboration checks
types, instantiates row variables at calls, and records typed-hole goals
with the expected type and names in scope. Functions can accept open record
rows, open variant rows, and open effect rows. Typed module applications
check each argument against its signature before producing the result
module.
[Typed definitions](../../reference/typed-definitions.md) ·
[Open effect rows](../../reference/checked-effects.md#open-effect-rows)

## Checks and execution

Parser round-trip tests compare canonical source over their fixture
corpus. The checked-score tests also exercise row instantiation,
destructuring, closure results, guard order, and typed-hole diagnostics.
The portable compiler reduces checked expressions during preparation.
See the effect chapter for how that reduction interprets requests and
resumptions. Live MIDI and CV routes read prepared tables during playback.
[Effects and handlers](./07-effects.md) ·
[Worked language examples](../../how-to/worked-language-examples.md)

## See also

- [Statements](./04-statements.md) for the top-level interpretation that consumes `\llbracket e \rrbracket`.
- [Patterns and events](./05-patterns.md) for the mini-notation interpretation referenced above.
- [Effect monad](./07-effects.md) for the `Term` and `Handler` semantics.
