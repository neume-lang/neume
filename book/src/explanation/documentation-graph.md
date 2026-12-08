# How the book groups concepts

An explanation of MIDI event timing assumes that the reader knows how
many ticks make up a beat. The book records that prerequisite as an edge
from MIDI export to tick resolution.

## From dependencies to pages

A reference page can group concepts when every pair has a reason to
appear together. Such a group is a *clique*. A direct prerequisite
supplies one reason. A shared interface or checked example supplies
another. A notebook that iterates, transforms, and exports the same
pattern can cover those operations together, regardless of the order in
which it explains iteration and transformation.

The prerequisite graph stores a source witness, an exact reference heading,
and an availability status for each node. The
[feature map](../reference/feature-map.md) uses those headings to index the
available features by topic. Each context names an
independent reason to teach its members together. A canonical page's
concept set must be a clique in the undirected graph built from those
contexts and direct prerequisite edges. A concept can belong to several
contexts. Longer tutorials revisit ideas from several reference pages
as their running examples grow.

## Order the tutorials

The tutorial graph also records where a reader first encounters each
concept. The Microhouse tutorial introduces pattern concatenation. The
fugue lesson reuses it to put four bars of rest before the alto's answer.

A tutorial page introduces a clique. Prerequisite paths and a few
explicit co-teaching contexts supply its edges. On each page we check
that the reader has met the prerequisites, either earlier on that page
or in a preceding lesson. The generator keeps the sidebar and the
sequence table in the same order. [Tutorial sequence](../tutorials/sequence.md)

## Maintain the map

Start from the feature's owner in the Rust implementation, CLI grammar,
Python bindings, test fixture, or checked release contract. Add the
concept and its immediate prerequisites in `book/feature-graph.toml`.
Choose the smallest page that gives it a usable explanation, then give
the node the page's actual heading. Add a context with its own source
witness if you need a new co-teaching relation.

```console
python3 scripts/check-doc-coverage.py --write
python3 scripts/check-doc-coverage.py
python3 scripts/check-tutorial-graph.py
mdbook build book
```

The check verifies concept membership, acyclic prerequisites, source
paths and optional source phrases, reference headings, and page cliques.
It also reconciles the workspace crate inventory, the CLI command tree,
the TUI command registry, and the Python module functions and classes with
their sources. The Rust book tests cover
executable examples and additional inventories such as the structural
schemas and pattern-transform registry.
