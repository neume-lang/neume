# Check Ableton Extensions SDK prerequisites

Run the preflight to check the installed Live build, Node version, and SDK
directory. The script checks that the SDK directory exists without reading
its contents.
[Ableton Extensions SDK][extensions]

## Obtain the prerequisites

The probe checks for Live Suite 12.4.5 public beta or a later public beta,
and Node 24.16.0 or newer. Obtain the SDK separately from Ableton under the
terms for the build you're using. Keep it outside your Neume checkout.

## Run the content-blind preflight

From the checkout, pass the paths to your Live app and SDK directory.

```console
./scripts/ableton-extensions-preflight.py \
  --live-app "/Applications/Ableton Live 12 Suite Beta.app" \
  --sdk-path "/path/to/ableton-extensions-sdk" \
  --require-ready
```

On macOS, the script reads the application's bundle metadata and runs
`node --version`. For Windows, give it the installed values with
`--live-version`, `--live-build`, `--live-edition`, and
`--live-channel public_beta`, and pass `--sdk-path` as before.

If you run the check often, set `ABLETON_LIVE_APP` and
`ABLETON_EXTENSIONS_SDK`. To keep a copy of the JSON it prints, use
`--output new-record.json` with a path that doesn't exist yet.

## Interpret the result

Read the `status` field. `blocked` comes with the prerequisites that failed.
With `--require-ready`, it also exits unsuccessfully. For instance, if the
SDK directory is missing, check the path and run the probe again.
`ready_for_restricted_audit` means the local setup passed the prerequisite
checks. Check edits and undo inside the Live build you intend to use.
[Preflight reference][preflight] · [Control Live transport with the Max patch][osc]

## Verify the preflight itself

```console
python3 -m unittest discover -s scripts/tests \
  -p 'test_ableton_extensions_preflight.py' -v
```

The tests use temporary bundles and directories. You can run them without
an SDK or a Live installation.

[extensions]: https://ableton.github.io/extensions-sdk/
[osc]: control-neume-from-ableton-live.md
[preflight]: https://github.com/neume-lang/neume/tree/main/integrations/ableton-extensions
