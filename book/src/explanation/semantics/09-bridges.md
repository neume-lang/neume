# Capability-indexed bridge semantics

Each registered semantic lens connects one language to a particular
musical capability. Its projection and construction can be partial.

## Indices and carriers

Let \(\mathcal{L}\) be the finite set of registered languages and
\(\mathcal{C}\) the finite set of route capabilities:

\[
\mathcal{C} = \{\mathsf{score}, \mathsf{pattern}, \mathsf{transform},
\mathsf{tuning}, \mathsf{harmony}, \mathsf{routing}, \mathsf{automation}\}.
\]

For each language \(L\), let \(D_L\) be its native document carrier. The
carrier is tagged because text and binary documents are not interchangeable:

\[
D_L = \mathsf{Text}(\mathsf{String}) + \mathsf{Binary}(\mathsf{Bytes}).
\]

For each capability \(c\), let \(A_c\) be its focus carrier. These are existing
owners in the Neume architecture:

\[
\begin{aligned}
A_{\mathsf{score}} &= \mathsf{Composition}(\mathsf{AnnotatedMidiEvent}) \\
A_{\mathsf{pattern}} &= \mathsf{Name} \rightharpoonup \mathsf{Pattern}(\mathsf{AnnotatedMidiEvent}) \\
A_{\mathsf{transform}} &= \mathsf{Name} \rightharpoonup \mathsf{TransformTerm} \\
A_{\mathsf{tuning}} &= \mathsf{TuningTable} \\
A_{\mathsf{harmony}} &= \mathsf{List}(\mathsf{TonalChord}) \\
A_{\mathsf{routing}} &= \mathsf{TypedBusGraph} \\
A_{\mathsf{automation}} &= (\mathsf{Owner}, \mathsf{Parameter}) \rightharpoonup \mathsf{ParamAutomation}.
\end{aligned}
\]

The bridge does not define competing copies of these types.

The harmony focus is separate from the score focus because annotated MIDI
events intentionally normalize pitch spelling. `TonalChord` retains the
spelling-aware structure needed for Neume chord symbols and MusicXML harmony.

## Partial semantic lenses

When language \(L\) implements capability \(c\), it supplies a partial
projection:

\[
\mathsf{project}_{L,c}: D_L \rightharpoonup A_c \times C_{L,c}
\]

and a replacement operation:

\[
\mathsf{put}_{L,c}: D_L \times (A_c \times C_{L,c}) \times P
\rightharpoonup D_L.
\]

\(C_{L,c}\) is typed complement state. \(P\) is the loss policy. Partiality
captures syntax that the grammar accepts but the capability cannot denote,
focus values a target cannot construct, and losses forbidden by policy.

A target also exposes a constructor:

\[
\mathsf{create}_{L,c}: A_c \times C_{L,c} \times P
\rightharpoonup D_L.
\]

The Rust traits are capability-specific. For example,
`ScoreSemanticLens`, `PatternSemanticLens`, `TransformSemanticLens`, and
`TuningSemanticLens` each select a different focus and complement. Routing and
automation follow the same pattern with their established owners.

## Checked laws

Evidence revision 8 records route-law results separately for each pair
\((L,c)\). The principal checked laws are as follows.

### Unchanged put

If projection succeeds, replacing a document with its own projection preserves
the exact native carrier:

\[
\mathsf{put}_{L,c}(d, \mathsf{project}_{L,c}(d), p) = d.
\]

This law depends on the complement. Discarding exact layout, source functions,
bus identity, Scala tokens, or target controls would make the equality false.

### Constructor projection

When construction succeeds, projecting the result recovers the requested
focus:

\[
\pi_A\left(
  \mathsf{project}_{L,c}(\mathsf{create}_{L,c}(a,k,p))
\right) = a.
\]

The recovered complement need not be byte-for-byte identical to \(k\). A
target may normalize native spelling or layout while retaining the fields its
contract names.

### Put after put

Where the route exposes stateful replacement and both operations succeed, the
last replacement is authoritative:

\[
\mathsf{put}_{L,c}(
  \mathsf{put}_{L,c}(d,(a_1,k_1),p),
  (a_2,k_2),p
) = \mathsf{put}_{L,c}(d,(a_2,k_2),p).
\]

The evidence records the exact equivalence compared, corpus identity,
and passing case count. Each result applies to the recorded witnesses.

## Translation is composition at a fixed capability

For source language \(S\), target language \(T\), and capability \(c\), a
translation is:

\[
\mathsf{translate}_{S,T,c}(d,p) =
\mathsf{create}_{T,c}(a,\mathsf{adapt}_{S,T,c}(k),p)
\]

where \((a,k) = \mathsf{project}_{S,c}(d)\).

`adapt` carries the typed complement and records any target losses
under the route's policy.

For routing and automation, `adapt` is currently undefined across Neume and
Tidal unless an explicit target carrier and lawful identity correspondence are
provided. Their same-language lens laws are positive, but raw cross-language
document translation rejects rather than inferring bus or parameter identity.

For harmony, `adapt` is directional. MusicXML-to-Neume retains MusicXML voice,
entity, divisions, and onset slots in the complement. A raw Neume-to-MusicXML
request has no such slots and is undefined. A Neume edit derived from an
existing MusicXML document can return through the retained complement when its
arity still matches the existing slots.

A route exists when the source projects and the target constructs at
the same capability. Grammar registration alone supplies the syntax
and its parser.

## Route discovery and ambiguity

For current document \(d\), target \(T\), and policy \(p\), discovery computes:

\[
R(d,T,p) = \{c \in \mathcal{C} \mid
\mathsf{translate}_{S,T,c}(d,p)\ \text{is defined}\}.
\]

The unqualified document translator follows this rule:

\[
\begin{cases}
\text{unsupported} & |R| = 0 \\
\text{the unique translation} & |R| = 1 \\
\text{ambiguous} & |R| > 1.
\end{cases}
\]

A voice can qualify as both a finite score and a pattern. If both routes
are available, the caller must select the capability.

## Loss as a target-indexed judgment

For a score field \(f\), target \(T\), and source focus \(a\), the translation
plan assigns one disposition:

\[
\delta_{T}(a,f) \in
\{\mathsf{native},\mathsf{normalized},\mathsf{retained},\mathsf{rejected}\}.
\]

`native` means the target syntax carries the field directly. `normalized`
means the target carries a declared canonical representative. `retained` means
the complement preserves the field without claiming native target behavior.
`rejected` means the target cannot preserve the field under the default policy.

The other route families record their typed complement and scoped notation or
implementation losses in the evidence manifest. A complement is not evidence
of target execution.

## Grammar optics are a different layer

For grammar-backed text languages, Panproto supplies a schema-level optic and
canonical parse/pretty machinery. Its evidence asks whether parsed vertex kinds
and edge shapes survive the named corpus. Operational source evidence asks
whether native bytes survive parse followed by emit.

Neither statement implies a semantic route law. Conversely, MusicXML, SMF, and
SCL use dedicated structural codecs and can have semantic routes without a
Panproto grammar optic. SCL preserves its checked schema section while
canonicalizing comments and layout, so it carries a source-byte counterexample
rather than an exact-source claim.

## Evidence product

For each language, revision 8 stores a product of independent claims:

\[
E_L = G_L \times X_L \times
\prod_{c \in \mathcal{C}} (R_{L,c} \times C_{L,c} \times \Lambda_{L,c})
\times P_L \times Q_L.
\]

Here:

- \(G_L\) is grammar evidence;
- \(X_L\) is exact source evidence;
- \(R_{L,c}\) is route-law evidence or an explicit unsupported result;
- \(C_{L,c}\) names retained complement fields;
- \(\Lambda_{L,c}\) names notation and implementation losses;
- \(P_L\) is downstream parse evidence; and
- \(Q_L\) is downstream execution evidence.

Manifest validation requires every authoritative `RouteCapability` exactly
once for every language. Adding a new capability without adding its evidence
records makes the manifest invalid.

Downstream `verified` and `rejected` results require an exact runner version,
invocation profile, corpus, artifact identity, and SHA-256 digest. `not_run`
requires an explicit reason. A route-law result cannot upgrade downstream parse
or execution.

## Nonclaims

The current design does not claim:

- total translation for any pair of full programming languages;
- a common representation for arbitrary synthesis graphs and notation scores;
- universal lens laws beyond the registered finite corpora;
- text rendering for binary SMF documents;
- dynamic Tidal orbit routing;
- dynamic Neume automation expressions; or
- downstream execution merely because target construction succeeded.

These nonclaims are part of the semantic contract, not missing error handling.
