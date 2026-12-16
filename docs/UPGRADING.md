# Upgrading ForgeDB

What a release requires you to *do*, as opposed to what changed in it. The
[CHANGELOG](../CHANGELOG.md) is the mechanical record of every shipped commit; this file
is the short list of actions — a data-directory migration, a schema edit, a client change
— without which an upgrade breaks something.

Only releases that need action appear here. Newest first. If a version is absent, it was
drop-in: rebuild and go.

Version policy is [`SEMVER.md`](SEMVER.md); pre-1.0, a **minor** bump is where breaks land.

---

## 0.6.0

Four breaks. The fourth applies to every data directory.

1. **The browser target was removed** (#593). Every retired spelling fails with an error that
   names the removal.
2. **A configured JWT issuer or audience is now required in the token** (#614). A token that
   used to pass can now get a 401.
3. **The generated REST server refuses query parameters it does not recognise** (#508). A
   request that used to get a 200 can now get a 400.
4. **Every data directory must be migrated with `forgedb migrate engine`** (#267). The engine
   format generation is now 3, and a 0.6.0 app refuses to open a directory written by 0.5.x or
   earlier until it is migrated.

### 1. The browser target was removed

ForgeDB no longer generates, builds or serves anything for the browser. Removed:

- the WASM read-replica: `forgedb generate browser --replica`, the `browser-replica` value of
  `[generate].targets` and its older spelling `wasm`, the `wasm/` package in the build cache, and
  `forgedb build --print-artifact wasm`;
- the `--replica` mode flag on `forgedb generate`;
- the `[wasm]` table in `forgedb.toml`;
- the generated `/replicate` WebSocket endpoint, whose only consumer was the replica;
- the `forgedb-storage-web` crate, and the `wasm32` branches in `forgedb-storage`,
  `forgedb-types` and `forgedb-wal`.

The replica was built before the placement, delivery and fingerprint model every other target
now follows (#332, #337, #338), and the documentation still offered it to app builders as a
current feature. It is removed rather than deprecated. Browser support may return later, from a
new design rather than this one; #563 records that.

`browser-replica` and `wasm` in `[generate].targets`, `--replica` and a `[wasm]` table each fail
with an error that names the removal, not the generic unknown-value error. The next `forgedb
generate` also deletes a leftover `wasm/` package from the build cache.

**What stays.** These have native users and are unchanged:

- The `forgedb-storage` facade. Generated code and released scaffolds import `forgedb_storage`
  by name; it now re-exports `forgedb-storage-native` only. No import changes.
- The durable replication broker (`forgedb-changefeed::durable`), `[runtime].replication`, and
  the generated `apply_frame` / `recover_to`. Point-in-time recovery works as before
  ([BACKUP_RECOVERY.md](BACKUP_RECOVERY.md)); the broker's log is now read only by recovery,
  not served over the network.
- The `/subscribe` and `/live-query` WebSocket routes.

**Remedy:**

1. Delete `browser-replica` (or `wasm`) from `[generate].targets`, delete the `[wasm]` table, and
   remove `generate browser --replica` and `--print-artifact wasm` from scripts and CI.
2. Replace the replica in your client. Read through the generated REST API, for example with the
   TypeScript SDK (`forgedb generate node --sdk`), and take live updates from
   `/live-query/<model>` or `/subscribe/<model>`. Those streams are in-process and best-effort,
   not resumable: after a reconnect a live query starts again from a fresh `Init`. ForgeDB has
   nothing for offline reads in the browser; if your app needs them, it has to cache the data
   itself.
3. If you set `[runtime].replication = true` only so the replica could follow `/replicate`, set
   it back to `false`: the broker costs a second fsync barrier on every write. Keep it `true` if
   you use point-in-time recovery.
4. If you depend on `forgedb-storage-web` directly, it stays at 0.2.0 and gets no further
   release.
5. If you need the replica as it was, stay on 0.5.x.

### 2. A configured `iss` or `aud` must be present in the token

With `[auth].issuer` (`FORGEDB_JWT_ISSUER`) set, the JWT guard used to reject a token whose
`iss` was wrong but accept one that had no `iss` at all. The same held for `[auth].audience`
(`FORGEDB_JWT_AUDIENCE`) and `aud`. A token without the configured claim is now rejected with
401, the same as a wrong one. With neither key set, nothing changes.

This is in `forgedb-auth` 0.3.0, and generated servers now depend on `forgedb-auth = "0.3"`.
`AuthConfig` gained two fields, so Rust code that builds an `AuthConfig` with a struct literal
must set them (or use `..Default::default()`).

**Remedy:** if your identity provider issues tokens without `iss` or `aud`, either have it add
the claim or turn the requirement off for that claim:

| `forgedb.toml` | Runtime env |
|---|---|
| `[auth] allow_missing_issuer = true` | `FORGEDB_JWT_ALLOW_MISSING_ISSUER=true` |
| `[auth] allow_missing_audience = true` | `FORGEDB_JWT_ALLOW_MISSING_AUDIENCE=true` |

Either switch accepts a token that omits the claim. A token that carries a wrong value is
still rejected. The env vars accept `true`, `false`, `1` or `0`; any other value stops the
server at startup.

### 3. Unknown query parameters are a 400

A generated list route (`GET /api/<model>`) used to ignore a query key that named no field, so
`?titel=x` returned the whole table with 200. The WebSocket routes `/subscribe/<model>` and
`/live-query/<model>` ignored such keys too, and streamed every event. Each of these now
answers 400 with an error that names the key and lists the accepted ones:

- **List routes** accept `limit`, `offset`, `sort`, `order`, `as_of`, `projection` (only on a
  model that declares a `@projection`) and every filterable field. Anything else is refused.
- **`/subscribe` and `/live-query`** accept only filterable fields. `limit`, `offset`, `sort`,
  `order`, `as_of` and `projection` do nothing on a stream, so they are refused there too.
- **Values of the recognised list keys are checked.** A `?sort=` naming no sortable field, a
  comma-separated `?sort=`, an `?order=` other than `asc`/`desc`/`ascending`/`descending` (any
  letter case), an empty `?order=`, and `?projection=` on a model with no projections are each
  400. A bad `?order=` used to fall back to ascending.

A model with a field named `limit`, `offset`, `sort` or `order` keeps that key as a filter.

The TypeScript and Rust SDKs type `order` as `asc | desc` and cannot send a bad one. The Go and
Python SDKs take `order` as a free string, so check what your code passes.

**Remedy:** remove the unknown keys from your clients. If something you do not control adds
keys to the request, such as a proxy or CDN adding a cache-buster or `utm_*` parameters, set:

```toml
[server]
allow_unknown_query_params = true
```

The list, `/subscribe` and `/live-query` routes then ignore keys they do not recognise. The
switch covers keys only: a bad `sort`, `order`, `as_of` or `projection` value is still 400. It
is applied when code is generated, so run `forgedb generate` and rebuild the server after
changing it.

### 4. Every data directory must be migrated (engine generation 3)

Nullable fields (`T?`, `?Model`), structs and fixed arrays used to be written as the raw
memory of the Rust value. That layout was whatever rustc chose: an `i64?` took 16 bytes, a
`None` wrote uninitialised bytes, and a `decimal?` was in `rust_decimal`'s private field
order. Crash recovery filled missing rows with zeros, which read back as `Some(false)` for a
`bool?` and as a present struct for a `Point?`. 0.6.0 writes every such value in a stated
encoding instead ([SCHEMA.md §7](SCHEMA.md#fixed-width-encoding)): a presence byte and a
little-endian payload, one byte for `bool?` and for a nullable enum. Columns get narrower
(`i64?` 16 → 9 bytes, a nullable enum 2 → 1) and nothing grows.

The engine format generation is now **3**. A 0.6.0 app opening a directory written by 0.5.x
(generation 2) or 0.3.x (generation 1) panics at open:

```
ForgeDB: data dir at <path>/post/manifest.json was written by engine format
generation 2, but this binary is generation 3 — ForgeDB's on-disk format changed,
your schema did not.  Run `forgedb migrate engine --src <dir> --dest <new-dir>`
with the app STOPPED; do NOT open it with mismatched code.
```

As in 0.4.0, the guard compares one manifest counter, so this applies to **every** data
directory, including one with no nullable, struct or array field.

**Remedy:** with the app stopped, and with the 0.6.0 CLI:

```bash
forgedb migrate engine --src ./data --dest ./data-gen3 --schema schema.forge
```

then point the regenerated app at `./data-gen3`. `--src` is left untouched and is your
rollback. A generation-1 directory goes to generation 3 in the same single command, with its
timestamps rescaled from seconds to microseconds on the way. A backup archive records the
generation it was taken at: restore it, then migrate the restored directory. An incremental
backup on top of a base taken at another generation is refused; take a fresh full backup
after migrating.

The hop reads the old layout the way the old binary wrote it, so it assumes it is compiled by a
Rust toolchain that lays out `Option<T>` and structs the same way as the one that built your
0.5.x app. The hop does not check this.

---

## 0.5.0

Nine breaks — four in `forgedb.toml`, four in the CLI surface, and one in the migration-record
format — plus one rename that breaks no input you write. **None of them touch a data
directory** — nothing on disk needs migrating, and every one of them is loud (a removed key,
flag or command errors and names its replacement; nothing silently changes behavior).

The four config breaks come first: the first three change only which config file applies to a
schema and what a config is allowed to contain, and the fourth also changes **which targets get
emitted**, because `["all"]` now genuinely means all. The three CLI breaks follow from one
change — **ForgeDB now owns the build** (#335): it compiles the code it generates, in a
workspace it owns, so `forgedb init` stops scaffolding a crate for you to compile and every
command that produces a compiled artifact names its app explicitly.

### 1. `[generate].schema` was removed

A config governs **every** schema beneath it, so it cannot name one — the same file may be
the nearest ancestor of several apps. It also admitted a loop: the config that named a
schema need not be the config that governs that schema.

```
error: forgedb.toml:6:1: `[generate].schema` was removed.

A config governs every schema beneath it, so it cannot name one: the same file may
be the nearest ancestor of several apps. It also admitted a loop — the config that
named a schema need not be the config that governs it.

The schema is named by the invocation or found beside you: pass `--schema <path>`,
or leave it out and keep the schema next to this file.
```

**Remedy:** delete the key. Pass `--schema <path>` per invocation, or keep the schema next
to the config (`schema.forge`, `schema.lang` and `schema.forgedb` are all still found).

### 2. Unknown tables and unknown keys are now errors

`forgedb.toml` used to ignore anything it did not recognize. It no longer does:

```
error: forgedb.toml:
TOML parse error at line 4, column 2
  |
4 | [projekt]
  |  ^^^^^^^
unknown field `projekt`, expected one of `project`, `generate`, `tenant`, `auth`, `runtime`, `storage`, `transaction`, `server`, `wasm`
```

This was sold as forward compatibility and was the opposite. A knob an older CLI did not
know **read as applied and was not** — `fsync = "never"` silently stayed `always`, and the
only evidence was the generated bytes. A misspelled `[projekt]` was worse still: identity
fell through to detection, and two projects could merge without a word.

**Remedy:** fix or delete the reported key. Every table `forgedb init` emits is recognized;
if a key you need is rejected, that key does not exist in this version.

### 3. Config is discovered by walking up from the schema

`forgedb.toml` used to be read from the current working directory and nowhere else. Now
ForgeDB walks **up from the schema's directory** and takes the nearest one, stopping at a
repository root, `$HOME`, or the filesystem root.

Two consequences for existing trees:

- **A schema that ran on built-in defaults may now inherit an ancestor config's knobs.**
  This is the feature, and it is still a behavior change. It bites only where a config
  already sits above a schema that had none of its own.
- **A relative output directory now resolves against the schema's directory**, not the
  CWD. This covers the built-in `generated` default as well as an explicit
  `[generate].output`; an explicit `--output` flag is the invocation's own word and is
  used verbatim. For a single app whose config sits beside its schema — every project
  `forgedb init` has ever produced — these are the same directory and nothing moves. It
  differs only when `--schema` points somewhere else, where the old behavior had **two
  apps in one project overwriting each other's generated code** in a single `./generated`.

**Remedy, if you want the old behavior:** put a `forgedb.toml` beside the schema, or pass
`-c/--config`, which is an outright override and does no walk.

### 4. `[generate].targets` is now required, and its values are respelled

Two breaks in one key, deliberately paired so an existing project edits it once.

**It is required.** It used to be optional, where *absent meant every target*. That reading
is the inverse of what the field default gives a caller, and #335 defines the package prune
against the **declared** set — so an absent value would collapse that set to whatever a
single invocation happened to select, and `forgedb generate rust` on a default project would
prune away the server, the bindings and the replica.

```
error: forgedb.toml:4:1: `[generate].targets` is required.

An absent value used to mean "every target", which is the opposite of what an
absent list normally means — and it leaves the set of packages to build undefined.

To keep exactly today's behavior, write:

    [generate]
    targets = ["all"]
```

**Which configs break:** one that declares a `[generate]` table without the key — including
every `forgedb init` scaffold from an earlier release, which wrote `output` and no `targets`. A
project with **no `forgedb.toml` at all**, or one whose config has no `[generate]` table, takes
the built-in `["all"]` and does not break.

**Its values now speak the same vocabulary the CLI does.** `forgedb generate node --sdk` has
always been the command; `typescript` was its config spelling, and the CLI *rejects* that word
outright. One name meaning two different things in two places is the kind of split that only
shows up when someone copies a value from a doc into the wrong file.

| Old config value | Now write | CLI equivalent |
|---|---|---|
| `typescript` | `node-sdk` (or `bun-sdk`) | `generate node --sdk` |
| `wasm` | `browser-replica` (removed in 0.6.0) | `generate browser --replica` (removed in 0.6.0) |
| `rust`, `api`, `openapi`, `stubs`, `ffi` | unchanged | `generate <name>` |
| `rust-sdk`, `python-sdk`, `go-sdk` | unchanged | `generate <runtime> --sdk` |
| *(no spelling existed)* | `node-runtime`, `bun-runtime`, `python-runtime`, `go-runtime` | `generate <runtime> --runtime` |

The old spellings still work and **warn**, naming the replacement. They are not silently
accepted — a deprecated value that behaves identically and says nothing is how the two
vocabularies drifted apart in the first place.

**Unknown values are now an error rather than a silent no-op.** `targets = ["napi"]` used to
emit **nothing at all**: the filter was present, so every real target was disabled, and
nothing was reported. It now names the legal set.

**`["all"]` genuinely means all.** Previously the opt-in targets (`ffi`, `wasm`, the three
REST SDKs) were reachable only by listing them explicitly, so a project with no `targets` key
never emitted them from `generate all` despite "absent means everything". Stated here so it is
not discovered as a regression: if you were relying on `all` skipping the browser replica, list
what you want instead.

### 5. `forgedb init` no longer scaffolds a Rust crate

`init` used to write a `Cargo.toml` and a `src/main.rs` and expect you to `cargo build` them.
It writes neither now. There is nothing in a fresh project to compile by hand:

```bash
forgedb init app
ls app          # schema.forge, forgedb.toml, README, deploy files — and NO Cargo.toml
forgedb generate all --schema app/schema.forge
forgedb build        --schema app/schema.forge
```

`forgedb build` compiles the generated packages in **its own** cargo workspace under
`~/.forgedb/projects/<id>/` (override with `FORGEDB_HOME`) and reports the artifact paths cargo
emitted — including the path of the generated server binary. It used to run a bare `cargo build`
in the current directory, which meant that pointing it at a directory holding an unrelated crate
compiled *that crate* and reported success.

**Your existing scaffold keeps working, and ForgeDB never deletes it.** `generate` still writes
`database.rs` and `api.rs` into your output directory — as a mirror of the copy it compiles, from
the same generator run, so the two cannot drift — and the scaffold's
`#[path = "../generated/database.rs"]` modules keep resolving. For a while you will have two ways
to run one server: your crate, and the cache's `server/`. That is stated rather than hidden. It
ends when you delete your scaffold crate.

In-tree Rust output (#338) does **not** end it — it is a different route, not a replacement.
`[placement].rust_package` emits a ForgeDB-owned cargo *package* holding the database as a
library; the `#[path]` bridge reaches a loose `.rs` file from a crate you own. If you move to
the package you delete your scaffold, and with it the server; if you keep the scaffold you keep
the bridge.

**What you lose, stated plainly:** the editable `src/main.rs`. If you had added a route, a
middleware layer or a tracing subscriber there, keep your crate — the mirror is exactly what
keeps it compiling. New projects get one server, in the cache, that ForgeDB owns and rewrites.

Four generated directories moved out of your output directory entirely — `ffi/`, `napi/`,
`pyo3/`, `replica/` — because ForgeDB compiles them now. If you have those from a previous
release, the next `generate` **replaces the generated `database.rs` inside each with a
`compile_error!`** naming what happened, reports the path, and leaves your `pyproject.toml` /
`package.json` / `go.mod` beside it untouched. That is deliberate: left alone those directories
would still *compile*, forever, against a database that no longer tracks your schema.

**Remedy:** none required for the scaffold itself. Delete the four superseded directories at
your convenience, and delete your scaffold crate when you no longer want the second server.

### 6. Every `forgedb migrate` subcommand requires `--schema`

`migrate` used to resolve `migrations/` — and the transformer crate — relative to the current
directory. It no longer resolves anything from the CWD:

```bash
forgedb migrate create "add note"        --schema schema.forge
forgedb migrate status                   --schema schema.forge
forgedb migrate build --from 1 --to 2    --schema schema.forge
forgedb migrate run   --from 1 --to 2    --schema schema.forge --src ./data --dest ./data-v2
forgedb migrate engine --src ./data --dest ./data-gen2 --schema schema.forge
```

The schema names the app, the app decides which project owns it, and the project decides which
build cache the transformer is compiled in. `migrate run` gained `--from`/`--to` for the same
reason: transformers are now range-stamped, so a range is how `run` names the one to execute.

This one fixes a real defect rather than only tidying: the transformer's generated `Cargo.toml`
declared a `[package]` with no `[workspace]` table, so emitting it under a foreign cargo
workspace root made it refuse to build (#328) — on `migrate engine`, which is the *mandatory*
v0.4.0 data-directory upgrade. There is deliberately **no fallback** to a `migrations/transform`
beside you; discovery failing is a hard error naming the cache path.

What stays in your tree is the lineage you author and commit: `migrations/<id>_*.json`,
`migrations/schemas/v<n>.forge`, and any `migrations/<id>/transform.rs`.

**Remedy:** add `--schema <path>` to every `migrate` invocation in your scripts and CI, and
`--from`/`--to` to `migrate run`.

### 7. Removed commands and flags

Each of these **errors and names its replacement**. None of them silently no-ops, which is the
whole point — a flag that reads as applied and is not is the failure mode this release deletes.

| Removed | Use instead | Why |
|---|---|---|
| `forgedb migrate up` | `migrate build` then `migrate run` | A wrapper over those two, not a capability. Its per-tenant sweep and version auto-detection are tracked as **#373**. |
| `forgedb migrate up --tenant-root` | a loop over `migrate run` (see [MIGRATIONS.md](MIGRATIONS.md)) | Same removal; **#373** restores the sweep. |
| `forgedb build --target <native\|wasm\|both>` | declare `browser-replica` in `[generate].targets` (itself removed in 0.6.0) | It ran `cargo build --target wasm32-unknown-unknown` **in your current directory** — i.e. it tried to build your axum server for the browser — and ran `rustup target add` behind your back. ForgeDB no longer mutates your toolchain; the driver issues the target split itself, and a missing target is already a clear rustc error telling you to add it. |
| `forgedb init --rust` | *(nothing — it is the only mode)* | `init` scaffolds no Rust crate at all now, so the flag had nothing left to select. |
| `forgedb init --api-only` | *(nothing — it is the only mode)* | Same: with no Rust scaffold, every project is what `--api-only` used to mean. |
| `forgedb migrate build -o/--output <dir>` | *(nothing — the cache decides)* | It named a directory for a crate ForgeDB now places itself, in the workspace it owns. |
| `forgedb migrate run --bin-dir <dir>` | `--from`/`--to` | Same: the transformer is resolved by app + range, not by a path you keep. |
| `forgedb migrate create --auto` | *(nothing — it is what the command does)* | Detecting schema changes is not a mode; there is no second mode to choose. To opt out of the *prompt* — and only the prompt — pass `--no-auto`. |
| `forgedb generate transform` | `forgedb migrate build` | It emitted the transformer source into a directory of your choosing; the transformer is a member of ForgeDB's build cache now. |

**Remedy:** grep your scripts and CI for these. Every one of them is a one-line substitution,
and every one of them fails loudly rather than quietly doing the wrong thing.

### 8. `migrate create` asks, and refuses to guess (#374)

Writing a **Rust** migration transform used to be the main path, and it inverted the project's
premise: a `.forge` schema is readable by someone who has never written Rust, and
`migrations/<id>/transform.rs` handed that same person a `serde_json::Value` and a `match` arm.

Three behaviour changes follow, and each of them can stop a script that worked in 0.4.

**a. There is no empty-template mode.** `migrate create` without `--auto` used to write a record
with `changes: []` and tell you to edit it by hand. Both are gone. A record's `changes` array is
derived from a schema diff, so it can no longer disagree with `migrations/schemas/vN.forge`.

**b. A change ForgeDB cannot prove is asked about — and in a non-interactive session it is a hard
error.** In a terminal you get a menu (a constant, a copy of another field, or "I'll write the
transform"). With stdin piped, stderr redirected, `--quiet`, or `--no-auto`, the **first** such
change exits non-zero naming it, and nothing is written.

```
Post.slug needs an answer and this session cannot ask for one (stdin is not a terminal…).
```

**Remedy:** run `migrate create` from a terminal, or give the field a `@default` in the schema so
there is nothing to ask. `@default` is now applied to existing rows on a migration — identically
by the reopen backfill and by the transformer — for `bool`, the integer types, `f64`, bare
`string`, `json`, `decimal` and a declared `enum` variant.

**c. A rename is now proposed rather than assumed.** One field dropped and one added of the same
type used to be recorded as a `RenameField` outright. It is a guess, and the two readings produce
opposite data: a rename carries every stored value across, a drop+add empties the column. ForgeDB
now asks, and with nobody to ask it records the **drop+add** — what the schema literally says.

**Remedy:** if you relied on rename inference in a script, re-run `migrate create` interactively
and confirm the rename, or accept the drop+add.

### 9. The migration-record format moved to version 1

Every record `migrate create` writes now carries `"record_version": 1` and, on any change that
needed one, an `answer`. **Records written by 0.4 keep working**: an absent `record_version`
reads as legacy, the on-disk key names are unchanged, and such a record re-serializes byte for
byte, so its checksum still verifies. A legacy hop with authored residue builds from its
`transform.rs` exactly as before, with a note that the next `migrate create` records answers.

What does change: `migrate build` **refuses a hop whose answer is missing**, before it generates
anything and before cargo is invoked. The check is against the record and the recorded scaffold
hash — never a grep for `TODO`, which you can delete without answering anything.

**Remedy:** none for existing lineages. If you hand-edited a record to strip an answer, re-run
`migrate create` for that hop.

### 10. Generated package names and exported C symbols were renamed

Not a break in anything you *write* — no key, flag or command changed — but every derived name
changed, so **the first build after upgrading rebuilds from scratch** and any already-linked FFI
or Go consumer must be rebuilt.

Names used to be `<schema-stem>-<hash>-<kind>`; they are now `<project_id>_<path segments…>-<kind>`:

```
schema-60acb6cba9beb3cf-core   ->   foo_services_blog-core
```

The old scheme's readable half came from the schema's *file name*, which discards the directory —
and `forgedb init` writes `schema.forge` for every project, so that half was the same constant for
every app and the hash carried all of the discrimination. Names are now built from the schema's
project-relative path, which is where the discriminating information actually lives.

**Remedy:** none required. Run your build again. If you link the FFI or Go binding, rebuild the
consumer — the exported C symbols carry the new prefix.

**New key, opt-in:** `[project].symbol_naming` selects how much of the path a name carries.

```toml
[project]
symbol_naming = "minimal"   # default — shortest suffix unique in the project
# symbol_naming = "uniform" # every segment, always
```

`minimal` is more legible; `uniform` is more *stable*. Under `minimal`, adding an app can rename a
sibling: dropping `app/blog/schema.forge` into a project that already has `services/blog/schema.forge`
turns `foo_blog` into `foo_services_blog`, which re-keys that app's cached packages and changes its
exported symbols. `uniform` narrows renames to schemas you actually move. Declare it at the
**project root** — it governs the whole app set, and a nested config declaring it has no effect.

The cache's own member directories are unaffected: they are still keyed by the path hash, so no
data directory and no cache layout needs migrating.

### 11. The Node binding's `main` moved, and compiled artifacts are ignored elsewhere

Two changes, both mechanical, both loud if you skip them.

**`generated/napi/package.json` now names `index.js`, not `forgedb.node`.** `forgedb build`
still delivers the addon as `forgedb.node`; what changed is that a generated entry module
loads it and refuses to hand it back if it was built from different generated source than
the code beside it. If `main` still points at the addon, `require()` resolves it directly
and that check never runs — present, correct, and never executed.

`forgedb generate` **repoints an existing `main`/`types` for you** and prints what it
changed; every other key in the file is preserved. If you had replaced `main` with something
of your own, ForgeDB leaves it alone — point it at `./index.js` yourself, or the check is
inert.

**The Python extension is delivered under a private name.** `generated/pyo3/` now holds a
generated `forgedb.py` beside `_forgedb_native.abi3.so`. `import forgedb` is unchanged; what
changed is that the name resolves to the generated module, which imports the extension and
checks the fingerprint first. Put `generated/pyo3` on `sys.path` exactly as before.

**The artifact ignore patterns moved out of the root `.gitignore`.** `forgedb init` used to
write `/generated/**/*.a` and `/generated/**/*.lib` there. Those hardcoded the literal
`generated/`, so they were already wrong for any project that configures `[generate].output`
— and `output` is a per-app setting. `forgedb generate` now writes a `.gitignore` **inside**
the output directory instead.

Nothing forces you to delete the two old lines from your root `.gitignore`; they are
redundant, not harmful. **Do commit the new `<output>/.gitignore`**, and do commit the shims
beside it (`index.js`, `index.d.ts`, `forgedb.py`, `forgedb.pyi`, `ffi/forgedb.h`) — they are
generated text like `types.ts`, they are covered by `generate --check`, and the load check
does not work without them.

One consequence worth knowing: the scaffolded root `.gitignore` ignores `*.js` and `*.d.ts`
project-wide, and the new subtree file re-includes them. That also un-ignores
`generated/replica/client/replica-worker.js`, generated text that has never been committable.

**CI needs the Rust toolchain for any in-process consumer.** Compiled artifacts are ignored,
so each machine builds its own with `forgedb build`. A CI job that only ran `npm test` or
`pytest` against a committed `.node` no longer has one to run against.

### What is new rather than broken

**`[toolchain]` is a new table**, and its name is a one-way door. It says where the interpreter a
non-Rust migration transform runs on lives, and which version will do — location and version
only, never which language (that is derived from `[generate].targets`). Because config parsing is
`deny_unknown_fields`, a project that adopts it can no longer be built by a 0.4 CLI.

```toml
[toolchain]
bun    = { path = "/opt/homebrew/bin/bun", min_version = "1.1" }
python = { path = ".venv/bin/python",      min_version = "3.11" }
```

`[project]` is now read rather than ignored, and it carries two keys that matter.

`[project].id` is your project's id, and **`forgedb init` generates it** — a directory slug
plus entropy, e.g. `storefront-7f3a9c2e`. Commit it: the id keys the build cache, so a
teammate or a CI runner resolving a different one is a different project. A tree without an
id still works — the id falls back to a hash of the root's path — but that hash changes if
the directory moves, which re-keys the cache and forces a cold rebuild. Adding the key by
hand pins it, and `forgedb project show` prints a usable value to paste.

The id is **generated, never derived from a package name**. Two projects both called `api`
in two repositories get different ids, which is the point. If two projects *do* end up
sharing one — which happens when a project directory is copied and the copy inherits its
`[project].id` — the second one is refused with a diagnostic naming the file and key to
change.

`isolated` says whether the schemas beneath a config form their own project or join an
enclosing one. **An omitted `isolated` means `true`** — deliberately the opposite of how a
missing boolean usually reads — so no existing tree regroups on upgrade. See
[the config docs](https://forgedb.dev/docs/config/generate/).

---

## 0.4.0

Three of these need action before the app starts, and one changes validation behavior
without stopping anything. In rough order of how much they can cost you:

### 1. Every existing data directory must be migrated (engine generation 1 → 2)

v0.4.0 is the first release to carry an **engine byte-format generation**, and it sets it
to `2`. Timestamps used to be stored as seconds and are now stored as **microseconds**
(`#254`), so the same eight bytes mean a different instant under the new code.

The generated `open()` refuses such a directory rather than mis-decoding it:

```
ForgeDB: data dir at <path>/post/manifest.json was written by engine format
generation 1, but this binary is generation 2 — ForgeDB's on-disk format changed,
your schema did not.  Run `forgedb migrate engine --src <dir> --dest <new-dir>`
with the app STOPPED; do NOT open it with mismatched code.
```

**This applies to every data directory, not only ones with timestamp fields.** The guard
compares a single manifest counter and has no opinion about your schema, so a directory
whose models contain no `timestamp` at all is refused just the same. Nothing is silently
mis-read either way — the failure is a panic at open, before the first request.

Any directory written by v0.3.x or earlier is generation 1: the field did not exist then,
and it defaults to `1` when absent.

```bash
# with the app STOPPED
forgedb migrate engine --src ./data --dest ./data-gen2
```

- `--dest` **must not already exist** (or must be empty). It is materialized, not
  written into.
- `--src` is **left untouched** — it is your rollback. Nothing migrates in place.
- The hop is a *generated* crate (default `migrations/engine`), built with
  `cargo build --release` as part of the command. It is generated rather than
  schema-blind on purpose: a nullable, arrayed, or struct-nested timestamp is an opaque
  fixed-byte blob that no schema-agnostic column pass can find, and 81 of the 247
  timestamp fields in the example corpus are nullable.
- Re-running against an already-migrated directory is a no-op, and migrating *backwards*
  (a directory stamped newer than your CLI) is refused with a message telling you to
  upgrade the CLI instead.

Then point the regenerated app at the destination.

This counter is orthogonal to the app's own schema-migration serial: the lineage transformer
replays *your* `migrations/` lineage, `migrate engine` replays *ForgeDB's* generations. An engine
bump changes no `.forge` and produces no lineage hop, which is why the lineage transformer would
run nothing here. See [`MIGRATIONS.md`](MIGRATIONS.md). (The command this described in v0.4.0 was
`forgedb migrate up`, **removed in 0.5.0** — see entry 7 above. `migrate engine` itself is
unchanged apart from now requiring `--schema`.)

### 2. `@length(N)` changed meaning — and it does not stop the build

This is the one to read even if you skip the rest, because a schema that still parses can
start rejecting data that used to be valid.

| written | v0.3.x | v0.4.0 |
|---|---|---|
| `@length(20)` | at most 20 characters | **exactly** 20 characters |
| `@length(1, 20)` | min 1, max 20 | unchanged |

The single-argument form was ambiguous on sight and got the less common reading, and a
min-only bound was inexpressible (`@length(1)` meant *max* 1, the opposite of the intent).
`@length` now takes named arguments — `@length(min: 3)`, `@length(max: 200)`,
`@length(min: 3, max: 64)` — in any combination (`#235`).

The old spelling still parses and **warns**, naming the remedy:

```
`@length(200)` now means an EXACT length of 200; it previously meant a maximum of
200. Write `@length(max: 200)` to keep the old meaning, or `@length(200)`
deliberately to require exactly 200.
```

A warning does not fail generation. Left unchanged, `title: string @length(200)` starts
rejecting every title that is not exactly 200 characters with a 422 — so grep your schemas
for single-argument `@length` and rewrite it to `@length(max: N)`.

The pair form says nothing and needs no change.

### 3. Every model now needs an identity field (fatal)

A model with no identity field is a **parse error**, not a convention (`#248`). Identity is
either a field literally named `id`, or the first `+` auto-generate field; `id` wins by
name wherever both are present. Convention remains `id: +uuid`.

The admitted identity types are `uuid`, `u32`/`u64`/`i32`/`i64`, `timestamp(s|ms|us)`,
`string(N)`/`string(N!)`, and a required FK (`*Model`) that resolves to one of those. A
model keyed on anything else gets one positioned error naming the field and the allowed
set. Full rules: [`SCHEMA.md`](SCHEMA.md).

### 4. Timestamps are RFC 3339 strings on every wire surface

A `timestamp` serializes as an **RFC 3339 string** (`"2026-08-11T12:00:00Z"`) rather than a
number, everywhere serde is involved: REST JSON, the TypeScript SDK, the Rust / Python / Go
SDKs, OpenAPI (`format: date-time`), and REST filter query parameters (`#254`).

Clients that read or write timestamps as epoch numbers must be updated. Two things
deliberately did *not* change: index keys stay the stored number, so ordering stays
numeric; and storage is always `i64` microseconds regardless of the declared precision.

`timestamp` also now declares its precision — `timestamp(s|ms|us)`, bare meaning `ms`,
no `ns`. The declared unit is the quantum a written value is floored to. An instant outside
RFC 3339's `0000`–`9999` range is a 422.

### 5. `char(N)` is now `bytes(N)` (warns)

`char(N)` was a false friend — SQL's `CHAR(N)` is fixed-length *text*, while this type is
raw fixed-size bytes with no UTF-8 guarantee and no text semantics. It is spelled
`bytes(N)` (`#233`). The old spelling still parses and warns that it will be removed in the
next major version.

`bytes` is a *contextual* keyword, so a field already named `bytes` keeps working.

### 6. Rust API changes (only if you depend on the substrate crates directly)

Generated code is regenerated and needs nothing. These matter only if your own code links
the published crates:

| crate | change |
|---|---|
| `forgedb-types` | `Timestamp::from_seconds` / `as_seconds` **removed** — the unit is microseconds now. Added: `Display`, `FromStr`, `floor_to_micros`, `is_rfc3339_representable`, and `InlineStr<BYTES>` |
| `forgedb-storage*` | `Manifest` gains `engine_version`, and its schema serial is now the field `schema_version` (the on-disk key stays `format_version`). A dead second `schema_version` key is gone. Public struct literals stop compiling |
| `forgedb-backup` | `ModelMeta` mirrors the manifest, so it takes the same two changes. `BackupMetadata.schema_version` now reports the app's real migration serial instead of a hardcoded `1` |
| `forgedb-migrations` | `MigrationLineage::current_format_version` → `current_schema_version`, and the free function likewise — the counter is the *app's* serial, and the name `format_version` now belongs to the engine counter |

On-disk, both new manifest counters are `#[serde(default)]`: a manifest written by an older
binary still deserializes. The Rust break is about struct literals, not bytes — which is
why generation 1 → 2 needs a *value* migration (step 1) and not a layout one.

---

## Earlier releases

**0.3.2, 0.3.1, 0.3.0 and 0.2.1** were drop-in — no data migration, no schema edit, no client
change.

**0.2.0** was the first public release, so there is nothing to upgrade *from*. It is marked
breaking because `forgedb-wal` dropped its structured/transaction API in favor of the opaque `Raw`
record path; that only ever affected code linking the crate directly during pre-release
development.

See the [CHANGELOG](../CHANGELOG.md) for the full per-release detail.
