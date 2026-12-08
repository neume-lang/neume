# neume-bundle

A `.neume-bundle` moves a project and its locked files between compatible
hosts. `neume-bundle` writes, checks, and extracts that archive.

> **Status:** Neume is prerelease. Public APIs may change without compatibility
> layers.

## Purpose

To give a collaborator a score, its profile, and an audio clip you recorded,
pack the specification, lock, and performance snapshot together.
A single bundle can carry local modules, extensions, adapters, assets,
takes, and optional stems with the same identities and bytes as the original.

## Highlights

- Canonical portable paths and SHA-256 digests for every ordinary file.
- Bounded streaming pack, inspect, verify, and unpack operations.
- Byte-for-byte preservation of the specification, lock, and snapshot.
- Explicit external plugin, device, and native-package requirements.
- Staged validation followed by one final publication rename.

## Use

Use the command line interface for normal work:

```console
neume project bundle pack piece.neume-spec.toml \
  --lock piece.neume-lock.json \
  --project piece.neume-project \
  --output piece.neume-bundle

neume project bundle inspect piece.neume-bundle
neume project bundle unpack piece.neume-bundle --destination ./piece-copy
```

## Boundaries

Unpacking checks the original specification, lock, and snapshot under their
own schemas. The manifest records the paths and SHA-256 digest of each file.
Unpack into a new destination. The command validates the archive before
staging files and publishes the directory in one rename. Coordinate with
other writers when they share its destination parent.

The archive can record requirements for plugins, devices, and native
packages. Install those on the receiving host, then inspect the bundle
before you try to play it.

## Documentation

See the [portable bundle reference](../../book/src/reference/project-bundles.md)
and the [crate map](../../book/src/reference/crate-map.md).

[MIT license](../../LICENSE)
