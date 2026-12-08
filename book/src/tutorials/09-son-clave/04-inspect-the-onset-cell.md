# Bring in a response

Give the first part of a phrase to one synth and the last part to
another. Write it as one pattern and assign its attacks with the
`call_response` role scheme. Solo each voice in turn, then play the two
together.

```neume
{{#include ../../../../examples/book/son-clave/lesson-04-response.neu:exchange}}
```

Give the bell two bars of rests before its first note, as with the kick
in the [microhouse arrangement](../03-microhouse/05-arrangement.md). The
bell enters at bar 2 (counting from zero), at the start of the second
section.

```neume
{{#include ../../../../examples/book/son-clave/lesson-04-response.neu:bell}}
```

Try following the bass through the bell's first entrance. The
texture changes while the repeating bass and clave carry on.
In the longer example I've used that kind of contrast between
the sections marked *canto* and *montuno*. For what singers do in
pregón and coro, listen to how the repeated answer relates to the
sung language and phrasing.
[Manuel 2009](https://academicworks.cuny.edu/jj_pubs/315/) ·
[Smithsonian Folkways lesson](https://slides.com/smithsonianfolkways/music-of-puerto-rico-09-notes/fullscreen)

```sh
neume play examples/book/son-clave/lesson-04-response.neu --output /tmp/lesson-04-response.wav --seconds 11
```

## Full scores

- [Eight-bar canto and montuno study](https://github.com/neume-lang/neume/blob/main/examples/book/son-clave/04-onset-map.neu)

[Compose with a cycle whose groups have unequal lengths](../10-ottoman-aksak/index.md).
