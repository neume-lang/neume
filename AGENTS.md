# Working on Neume

- Follow [CONTRIBUTING.md](CONTRIBUTING.md) for changes, evidence, and GitHub issues and pull requests. Check the [crate map](book/src/reference/crate-map.md) before moving behavior between owners.
- Use scoped Conventional Commits for commit subjects and pull request titles. Write `type(scope): imperative summary`, using the affected crate without `neume-` or a stable surface such as `book`, `ci`, `github`, or `release`. Add `!` before the colon and a `BREAKING CHANGE:` footer when a caller needs to migrate.
- Keep ChatGPT and agent references out of commit messages.
- Use `type/scope` for work branches, for instance `feat/embedded` or `ci/workflows`. Never use `codex` as a branch name or prefix.
- Follow the [release procedure](RELEASING.md) for candidate, evidence, and publication changes.
- Follow supplied project voice guidance when writing for readers and contributors. Keep private working notes, personal inputs, and local evidence in ignored locations.

## Current release sequence

- Push the reviewed `v0.1.0` tag first. A version-tag push starts the GitHub release workflow.
- For `v0.2.0`, wait for comprehensive CI on the release PR before merging into `main`. Wait for CI on the merged `main` commit before tagging it.
- Complete the release evidence and recorded approval gates for both versions.
