# neume-web

`neume-web` runs Neume's standard compiler and a built-in synth preview in
a browser worker. The editor sends the same revisioned source commands as
the native application port. The worker keeps the prepared score available
while the author fixes a draft.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

The worker accepts JSON commands and returns JSON results. It writes stereo
samples in WebAssembly memory for the browser to transfer in one buffer.
Source edits use the document owner's UTF-8 limits. The preview bounds the
duration and note count before allocating audio. The editor starts playback
only after it has received the new buffer.

[Run the workbench preview](../../examples/workbench/README.md)
