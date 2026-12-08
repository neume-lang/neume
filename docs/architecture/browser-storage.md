# Browser project storage

The browser storage fixture stores immutable revision manifests and a
pointer to the current revision. Manifests address assets by SHA-256. The
catalog resolves a digest to an already closed OPFS file or a bounded
set of IndexedDB chunks. The two adapters share the manifest format.
[Run the storage fixture](../../examples/browser-storage/README.md)

## Commit a revision

1. Snapshot the source and immutable `Blob` inputs. Hash each asset.
   When the digest exists, verify the existing size and bytes.
2. Stage new assets at randomly assigned storage addresses. Close
   the OPFS writer or commit the IndexedDB chunk transaction. Read
   back the bytes and verify their count and digest.
3. Open one strict-durability IndexedDB write transaction over the
   head, revision, and catalog. Compare the expected revision with the
   current head. Add new digest entries and the immutable revision,
   then advance the head in that transaction.
4. Report success after IndexedDB's completion event. If a concurrent
   writer has advanced the head, report both revisions. A retry can reuse
   an already published digest when its contents match.

Two writers can stage the same digest independently. A stopped writer
can leave a staged object while the earlier head stays readable. A reader
follows a head snapshot through the immutable revision and catalog
entries. A failed asset check identifies the project, revision, asset,
digest, and expected size. The caller can inspect an earlier valid
revision to recover its state. [Repository implementation](../../examples/browser-storage/repository.js) ·
[IndexedDB transaction lifecycle](https://w3c.github.io/IndexedDB/#transaction-lifetime) ·
[OPFS writable files](https://fs.spec.whatwg.org/#api-filesystemfilehandle)

## Fixture scope

The fixture runs on a loopback origin in Chromium. It exercises competing
writers, reuse of identical content, transaction rollback, and termination
of a worker after its OPFS writer closes. It also checks missing and
corrupt assets, Cache Storage deletion, and page reload. The fixture
accepts eight assets per revision, caps each asset at 4 MiB, and
stores fallback data in 64 KiB chunks.
[Browser check](../../examples/browser-storage/check.js) ·
[Browser repository issue](https://github.com/neume-lang/neume/issues/16)
