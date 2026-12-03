# Publishing ForgeDB crates

How to publish the `forgedb-*` crates to crates.io without breaking an installed user. The
compatibility policy is in [SEMVER.md](./SEMVER.md), and the crate catalog is in
[PUBLIC_CRATES.md](./PUBLIC_CRATES.md).

## What is published

- **Substrate crates**, which generated code links against: `forgedb-types`, `forgedb-storage`
  with its backends `forgedb-storage-native` and `forgedb-storage-web`, `forgedb-wal`,
  `forgedb-changefeed`, `forgedb-auth`, `forgedb-query-params`, `forgedb-compaction`,
  `forgedb-txn`, `forgedb-coordinator`. These are a stable API. (`forgedb-storage-web` is being
  removed, #593.)
- **Compiler internals**, published only so `cargo install forgedb` builds from the registry:
  `forgedb-parser`, `forgedb-codegen`, `forgedb-validation`, `forgedb-migrations`,
  `forgedb-backup`, `forgedb-watcher`, `forgedb-lsp-server`, and the `forgedb` CLI itself. They
  have no stable API.
- Not published: `forgedb-source-guard` (test-only) and the inspector app.

Every crate has its own version line. Bump only the crates that changed, by the rules in
[SEMVER.md](./SEMVER.md): before 1.0, a breaking change bumps the minor version and an additive
change bumps the patch.

## Deciding what needs a publish

Comparing in-tree version numbers with crates.io does not work. A crate whose source changed
without a version bump has matching numbers and still needs a publish. Check two things instead.

**1. Diff each crate against what is published.**

```sh
curl -sL "https://static.crates.io/crates/$C/$C-$V.crate" | tar xz
diff -rq "$C-$V/src"  "crates/<dir>/src"
diff -rq "$C-$V/docs" "crates/<dir>/docs"
```

Include `docs/` for substrate crates: their docs.rs text is pulled in from there at build time.

**2. Check every internal dependency requirement.** A crate whose only change is a dependency
version has an identical `src/` and still needs a publish. `forgedb-storage` is always this shape: it
only re-exports its backends, so a backend bump changes nothing but its manifest.

```sh
grep -Hn 'forgedb-[a-z-]* *= *{.*version' Cargo.toml crates/*/Cargo.toml
grep -H  '^version' crates/*/Cargo.toml
```

Every requirement must admit the in-tree version of the crate it names. When you republish a
crate, raise its dependents' requirements to the new version and republish them too. A stale
requirement passes every local build and `cargo publish --dry-run`, and fails only for someone
resolving from crates.io.

**Check for breaking changes before choosing the bump.** Look for removed or renamed `pub`
items, new public struct fields, and new variants on enums that are not `#[non_exhaustive]`. If a
dependent exposes the changed type in its own public API, the dependent's bump is breaking too
(`forgedb-codegen` takes a `forgedb-parser` type in `generate()`). Publishing a breaking change
under a patch version breaks `cargo install forgedb` for the already-released CLI, because its
caret requirements accept the new version.

## Publish order

A crate must be on crates.io before anything that depends on it. Dependencies first:

```text
forgedb-types  forgedb-wal  forgedb-changefeed  forgedb-auth
forgedb-query-params  forgedb-compaction  forgedb-txn
forgedb-storage-native  forgedb-storage-web            (need wal)
forgedb-storage                                        (needs both backends)
forgedb-coordinator                                    (needs txn, changefeed)
forgedb-validation  forgedb-migrations
forgedb-parser                                         (needs validation)
forgedb-codegen                                        (needs parser)
forgedb-watcher                                        (needs parser)
forgedb-lsp-server                                     (needs parser, validation)
forgedb-backup                                         (needs storage)
forgedb                                                (last)
```

For each crate, from the repository root:

```sh
cargo package -p <crate> --list
cargo publish -p <crate> --dry-run
cargo publish -p <crate>
```

The dry run of a dependent fails until the crate it needs is visible in the index.

## Version requirements in generated code

Generated code pins substrate versions. The pins are emitted from:

- `crates/codegen/src/core_pkg.rs`: the app's database crate
- `crates/codegen/src/server_pkg.rs`: the REST server
- `crates/codegen/src/transform.rs`: the offline data-migration programs
- `crates/codegen/src/engine.rs`: the engine-format migration crate
- `crates/codegen/src/wasm.rs`: the browser replica, until #593 removes it

The NAPI, PyO3 and FFI wrappers reach substrate through the core crate and pin none. When a
substrate bump changes what generated code needs, update these pins, plus the version tables in
[INSTALL.md](./INSTALL.md) and [PUBLIC_CRATES.md](./PUBLIC_CRATES.md).

**Publish before pinning.** If generated code starts needing a substrate crate or API that is not
on crates.io yet, an installed user cannot build it. Publish the substrate first.

## Proving an installed user can build

A build inside this checkout proves nothing, because path dependencies stand in for the
registry. Run the CLI somewhere else, with its cache outside the checkout too:

```sh
cd "$(mktemp -d)"
export FORGEDB_HOME="$(mktemp -d)"
forgedb init app
forgedb generate all --schema app/schema.forge
forgedb build --schema app/schema.forge
```

Then confirm that every `forgedb-*` package in `$FORGEDB_HOME/projects/*/Cargo.lock` has a
`registry+https://github.com/rust-lang/crates.io-index` source. Count the matches; checking for
the absence of path sources proves nothing, because a path dependency writes no `source` line.

CI runs this on every pull request into `main` (`.github/workflows/substrate-reclose.yml` and
`go-reclose.yml`).

## Binaries

`cargo install forgedb` builds the CLI from crates.io. Prebuilt binaries are built by
`.github/workflows/release.yml` (cargo-dist) when a version tag such as `v0.6.0` is pushed, and
attached to a GitHub release. [INSTALL.md](./INSTALL.md) lists every install path.

## Yanking

```sh
cargo yank -p <crate> --version X.Y.Z          # stop new resolutions from picking it
cargo yank -p <crate> --version X.Y.Z --undo
```

A yank does not delete the version. Follow it with a fixed release and update the pins.
