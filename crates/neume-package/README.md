# neume-package

A Neume package gives musical concepts names and specifies which
operations apply to them. Start with `PackageContract` to describe the
package, its sorts and qualified names, and the components it supplies.
Put the implementations in a `PackageDefinition` and register it with
`PackageRegistry::register`. Call `snapshot` when a reader needs an
immutable view for lookup, invocation, or completion.

For instance, a new theory can supply its own sort, analysis, and
realizer. The registry checks the sorts and the declared evidence before
making those components available. If you supply a review record, it
reuses the contract's provenance and modeling limits. A complete review
projection needs one record per installed package, including the review's
scope.

The downstream test loads a package written outside the registry crate.
Run it from the repository root to see how a package can add its own
vocabulary and operations.

```sh
cargo test --locked -p neume-package --test downstream_package
```

This is one of the Rust libraries included in the Neume release. The
workspace currently uses version `0.1.0`. Use the version that matches
your Neume libraries.
[Author an external package](https://neumelang.org/book/how-to/author-external-package.html) ·
[Structural system](https://neumelang.org/book/reference/structural-system.html) ·
[Downstream example](https://github.com/neume-lang/neume/tree/main/crates/neume-package/tests/fixtures/external-tradition) ·
[Package and cultural model review](https://github.com/neume-lang/neume/blob/main/PACKAGE_REVIEW.md)

[MIT license](https://github.com/neume-lang/neume/blob/main/LICENSE)
