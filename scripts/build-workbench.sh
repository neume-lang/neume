#!/usr/bin/env bash
set -euo pipefail

output=${1:?usage: bash scripts/build-workbench.sh OUTPUT_DIRECTORY}
mkdir -p "$output"
output=$(cd -- "$output" && pwd)
repository=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repository"

cargo rustc --locked --release -p neume-web --lib --target wasm32-unknown-unknown \
  -- -C strip=symbols
target_directory=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c \
  'import json, sys; print(json.load(sys.stdin)["target_directory"])')
cp "$repository/site/workbench/"* "$output/"
cp "$repository/examples/browser-storage/repository.js" "$output/repository.js"
cp "$repository/.github/brand/mark-dark.svg" "$output/neume.svg"
cp "$repository/examples/workbench/echoes-and-room.neu" "$output/echoes-and-room.neu"
cp "$repository/examples/workbench/first-loop.neu" "$output/first-loop.neu"
cp "$target_directory/wasm32-unknown-unknown/release/neume_web.wasm" "$output/neume_web.wasm"

python3 - "$output" <<'PY'
import hashlib
from pathlib import Path
import sys

root = Path(sys.argv[1])
digest = hashlib.sha256()
for name in ["index.html", "workbench.css", "workbench.js", "compiler.js", "mixer.js", "midi.js", "completions.js", "launch.js", "neume.svg",
             "first-loop.neu", "echoes-and-room.neu", "repository.js", "neume_web.wasm", "offline.js"]:
    digest.update((root / name).read_bytes())
worker = root / "offline.js"
worker.write_text(worker.read_text().replace("__BUILD_DIGEST__", digest.hexdigest()))
PY
