# Hand a Neume score to a DAW

Import MIDI to rewrite the melody of *Yaman in Teental*, and keep the
original render nearby for comparison. Keep the `.neu` file to trace
the exported notes back to the tuning, cycle, and roles that produced them.

```sh
output=$(mktemp -d)
python3 examples/integrations/daw/prepare.py --neume /path/to/neume "$output/transfer"
```

The command creates one transfer directory per score, *Cycle Flower*
and *Yaman in Teental*. Each holds the original source, MIDI and MPE,
an RPP file, a stereo master, aligned stems, and a DAWproject archive
made from those stems. The note files cover the complete work. The
audio files are three seconds long at 48 kHz and start at frame 0.
Open `handoff.json` when you need the file hashes, track counts, or
export diagnostics.

## Choose the transfer

| If you're working with | Start with |
| --- | --- |
| Notes and tracks | `score.mid`, with the initial tempo and track layout. *Cycle Flower* uses one Type 0 track. *Yaman in Teental* uses a Type 1 conductor track and three voice tracks. |
| Note-by-note pitch control | `score.mpe.mid` with a destination set up for its MPE channels and bend range |
| A REAPER session | `score.rpp`. Add instruments to the MIDI tracks. The project starts at the source's initial tempo and meter. |
| Audio contributions | `stems.dawproject` in a DAWproject host. It places stereo clips at the same origin, includes the exact WAV bytes, and sets the initial tempo and meter. |
| The sound of the final mix | `master.wav`. Use this to compare your edit with the rendered mix. |

The stem audio already includes the effects of any automation
applied in that capture. To see what you can reconstruct from the
stems, read the capture-stage descriptions.
[Offline stems](../../../book/src/reference/offline-stems.md)

The archive and metadata XML pass the DAWproject 1.0 schemas.
After importing, check how your DAW placed the clips and how the
chosen instrument handles pitch. The macOS probe checks how AudioToolbox reads the files and what
CoreMIDI receives during live clock output.
[DAWproject 1.0 schemas](https://github.com/bitwig/dawproject/tree/ee4dcdde75940f30e14e55401a26955a58b8322b) ·
[macOS MIDI probes](macos/README.md)
