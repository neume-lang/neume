# Check project storage in Chromium

The fixtures interrupt saves in Chromium and verify that the previous
revision still opens. They also test fallback when the latest revision
refers to a missing or damaged asset.

Run the script with Node 22 or later and a Chromium executable. It
serves the fixture on loopback and starts Chromium with a temporary
profile.

```sh
node examples/browser-storage/run.mjs /path/to/chromium
```

The script tests the automatically chosen Origin Private File System
(OPFS) route and an explicitly selected chunked IndexedDB route.
Both save a 147,577-byte asset, reject a stale save, and reuse
identical SHA-256 content across projects. The fixtures interrupt
four storage operations, including terminating a worker after it
closes a private blob. Each time, read the previous manifest under
the same origin.

The check also removes or corrupts an asset in the current revision
and opens the previous valid one. It deletes a disposable Cache
Storage entry and reloads the page to check that this cache is
separate from project data.
[Storage design and revision rules](../../docs/architecture/browser-storage.md)
