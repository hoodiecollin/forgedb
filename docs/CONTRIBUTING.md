# Contributing to ForgeDB

## Reporting a problem or proposing a change

Open a [GitHub issue](https://github.com/hoodiecollin/forgedb/issues). For a bug, include the
schema (or the smallest schema that shows it), the command you ran, what happened, and what you
expected. Questions and ideas that are not yet a concrete change can go in
[Discussions](https://github.com/hoodiecollin/forgedb/discussions).

## Setting up

[DEVELOPMENT.md](./DEVELOPMENT.md) lists the prerequisites (Rust, Bun, and Go, which the test
suite needs) and how to build and run the CLI.

## What a change must keep true

- **The schema is generated against, not interpreted.** Everything specific to an app's schema
  is generated at compile time. A published crate either knows nothing about schemas (the
  substrate crates) or exposes already-generated code to another language. A change that adds a
  library reading a schema at runtime will be redesigned or declined.
- **Generated code must compile.** The `insta` snapshots in `crates/codegen/tests` compare text
  only. If you change a generator, generate a schema that exercises the change and build the
  output. Accept snapshot changes with `cargo insta review`.
- **A bug fix includes a test that fails without the fix.**
- **No prose in source files.** No comments or doc comments in Rust, TypeScript, Go, manifests,
  workflows or the Makefile. Put explanations in names, test names, assertion messages, commit
  messages, issues, or the website. Directives (`//go:*`, `//export`, `// @ts-*`, `#!`) and
  `// Code generated … DO NOT EDIT.` markers are not comments. The one allowed comment is
  `// REGRESSION(#N): …` next to the test covering that fix. Public items in the substrate crates
  are documented in `crates/<crate>/docs/<item>.md`, attached with `#[doc = include_str!(…)]`.
- **User documentation goes on the website**, in `apps/website/content/docs`.

## Before opening a pull request

Run what CI runs, or at least the parts your change touches:

```sh
make test            # the test suite, plus building the examples
make clippy
make comment-check
make docs-check      # only needed if you changed a substrate crate
```

`make test-ignored` runs the slower tests that generate and compile whole crates. Run it if you
changed code generation, the build cache, or the generated API.

## Pull requests

- Open the pull request against `develop` if it changes code or documents behavior that is not
  released yet. Open it against `main` only if it is independent of unreleased code, such as a
  fix to the docs of something already shipped.
- Both branches require a pull request and a passing test suite. Pull requests are merged with a
  merge commit.
- Write commit messages in the conventional form (`feat:`, `fix:`, `perf:`, `docs:`, `chore:`,
  `refactor:`). `CHANGELOG.md` is generated from the `feat`, `fix` and `perf` commits, and a `!`
  after the type marks a breaking change.
- Reference the issue the change addresses. A pull request merged into `develop` does not close
  its issue automatically.

## License

By contributing, you agree that your contributions are licensed under either the
[MIT License](../LICENSE-MIT) or the [Apache License 2.0](../LICENSE-APACHE), at the user's
option.
