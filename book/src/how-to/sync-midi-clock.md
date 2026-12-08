# Synchronise to or from MIDI clock

A MIDI clock source sends 24 pulses per quarter note. The receiving
application estimates tempo from the interval between pulses. Choose
which application will set the tempo before configuring either port.

## Become a clock master

When Neume sets the tempo, run `neume midi list-outputs` and choose the port
that the DAW uses for incoming clock. Set the DAW to receive external clock,
then add these directives to your score.

```neume
@midi-clock master on 'IAC Driver Bus 1'
@midi-clock send-transport on
```

When you change Neume's tempo, the receiving application should follow it.
`send-transport on` adds Start, Stop, Continue, and Song Position Pointer.
Set it to `off` if you only need the pulses and want to start the other
application yourself.

## Slave to an external clock

When the DAW sets the tempo, use `neume midi list-inputs` to find the port on
which it sends clock. Then put the following in the score and start the
external transport.

```neume
@midi-clock slave on 'IAC Driver Bus 1'
@midi-clock pll-bandwidth 0.1
@midi-clock offset-ms 5
```

Neume's *phase-locked loop* (PLL) turns pulses into a tempo estimate. The
default bandwidth is `0.1`. Increase it if you want the estimate to follow
changes faster and can tolerate more pulse-to-pulse variation. The offset
applies a fixed latency correction in milliseconds. The example adds 5 ms. Compare the applications' timing to choose the
offset, which can also be negative.

## Inspect the PLL state

With the TUI runtime running, enter `:midi-clock` to see whether Neume is
sending clock, waiting for a lock, or following at an estimated tempo. If it
keeps waiting, check that the other application's clock output is enabled and
that its transport is running.

You can also select the port with `:midi-clock master on 'PORT'` or
`:midi-clock slave on 'PORT'`. These commands write the change into the
source. `:midi-clock off` clears it. To select a port for just one CLI run,
use `--midi-clock-master PORT` or `--midi-clock-slave PORT` with `neume play`.

[MIDI clock directives](../reference/directives.md#midi-clock) ·
[Find MIDI inputs](route-midi-in.md#list-available-input-ports) ·
[Find MIDI outputs](route-midi-out.md#list-available-output-ports)
