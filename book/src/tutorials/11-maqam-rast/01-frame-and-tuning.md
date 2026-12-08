# Compose inside the lower jins

Begin on the tonic, rise to the fourth degree, and come back to the
tonic. Keep both bars in the lower jins so that reaching the upper
region in a later version is easy to hear.

```neume
{{#include ../../../../examples/book/maqam-rast/lesson-01-lower-phrase.neu:frame}}
```

As in Yaman, the degree says where we are in the active
frame and the tuning gives that position a pitch. You can
read the opening `^1@2` as the first degree with the
weight of two ordinary slots.

```neume
{{#include ../../../../examples/book/maqam-rast/lesson-01-lower-phrase.neu:phrase}}
```

Listen to how the last note relates to that opening. Then
change the last `^1@2` to `^4@2`. The last note still
takes the same amount of time. See whether it sounds as
though it could stop there. Put back the original tonic
ending before we add another part.

```sh
neume play examples/book/maqam-rast/lesson-01-lower-phrase.neu --output /tmp/lesson-01-lower-phrase.wav --seconds 8
```

## Full scores

- [Four-bar lower-Jins phrase](https://github.com/neume-lang/neume/blob/main/examples/book/maqam-rast/01-frame.neu)

[Add a second line with a seeded walk](02-phrases-and-poles.md).
