# Ableton Extensions SDK prerequisites

Preview the Live Set edit in Rust against a fixture. Then check whether
the installed Live build and SDK meet the adapter prerequisites.
Applying the edit requires a verified adapter for that build.
[Preview an edit in Rust](../../crates/neume-ableton-set/README.md)

The preflight expects Live Suite 12.4.5 public beta or later, Node 24.16.0
or newer, and an authorized SDK directory. Check the terms for the SDK and
Live build you use. [Ableton Extensions SDK](https://ableton.github.io/extensions-sdk/)

## Check a local installation

From the checkout, give the script the app path and SDK path. It reads the
application metadata and checks the SDK directory entry. Keep the SDK and
reports outside the checkout.

```console
./scripts/ableton-extensions-preflight.py \
  --live-app "/Applications/Ableton Live 12 Suite Beta.app" \
  --sdk-path "/path/to/ableton-extensions-sdk" \
  --require-ready
```

If you run the check often, set `ABLETON_LIVE_APP` and
`ABLETON_EXTENSIONS_SDK`. The command prints JSON. Use `--output PATH` to
write it to a path that doesn't exist yet. [Report schema](preflight.schema.json)

`blocked` lists the failed checks. For instance, if `sdk_path` points to a
symlink, give the script the actual directory. `ready_for_restricted_audit`
means the local prerequisites passed. Verify reads, writes, and undo on the
exact Live build before you use the adapter. The report can contain local
paths. [SDK compatibility status](https://github.com/neume-lang/neume/issues/1)

If your task is to start Neume from Live or inspect the selected clip, use
the Max for Live patch. [Live transport and OSC](../ableton-osc/README.md)

## Test the prerequisite check

```console
python3 -m unittest discover -s scripts/tests -p 'test_ableton_extensions_preflight.py' -v
```

The tests use temporary bundle metadata and paths to check beta and stable
version handling, missing inputs, symlink rejection, and report creation.
