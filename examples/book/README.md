# Scores for the Neume book

Open a tutorial score beside its lesson to see which lines each edit adds.
For example, `spectral/01-two-partials.neu` defines a spectrum and the later
files retune a partial and ask for a realization. To try your own change,
copy that stage and pass your copy to `neume play`.
[Tutorial sequence and prerequisites](../../book/src/tutorials/sequence.md)

Find the first track and short arrangement under `foundations/`, pitch
gestures under `pitch-gesture/`, and the serial, spectral, and ensemble
studies in their named directories. Several tutorials link to a finished score you can compare with your
working file.

Use `cargo test -p neume-dsl --test book_examples` to check the links to
these programs and their parse and print round trips. For standalone
pieces or a patch that needs an external host, use the other two
collections.
[Compositions](../compositions/README.md) · [Integration examples](../integrations/README.md)
