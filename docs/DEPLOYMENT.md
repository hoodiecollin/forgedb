# Deploying a ForgeDB App

A ForgeDB-generated app is a single self-contained axum binary. `forgedb init`
emits a blessed container path (multi-stage `Dockerfile`, `.dockerignore`,
`docker-compose.yml`) and a 12-factor `main.rs` configured entirely from the
environment. This guide covers running it in production.

> New here? Do the [Getting Started](./GETTING_STARTED.md) loop first, then come
> back to deploy.

## The binary

The generated `src/main.rs` reads all config from the environment (no config
file at runtime), opens its data directory, and serves the REST + WebSocket API
plus the operational routes. It installs a `tracing` subscriber and drains
in-flight requests on `SIGINT`/`SIGTERM` (graceful shutdown), so a container
stop or `Ctrl-C` never severs a connection mid-write.

### Environment variables

| Var | Default | Purpose |
|---|---|---|
| `FORGEDB_HOST` | `127.0.0.1` | bind host — set `0.0.0.0` in a container |
| `FORGEDB_PORT` | `3000` | bind port |
| `FORGEDB_DATA` | `data` | data directory (the per-tenant root) |
| `FORGEDB_TENANT` | *(unset)* | tenant this process serves → opens `<FORGEDB_DATA>/<tenant>` |
| `RUST_LOG` | `info` | log level filter (`tracing-subscriber` env-filter) |
| `FORGEDB_LOG_FORMAT` | *(text)* | set `json` for machine-parseable log lines |
| `FORGEDB_CORS_ORIGINS` | *(unset)* | comma-separated origins allowed to call this API cross-origin |

## Cross-origin access (CORS)

**Set `FORGEDB_CORS_ORIGINS` whenever the browser page and the API are not on the
same origin.** The generated TypeScript SDK is `fetch`-based against a `baseUrl` you
supply, which is exactly that deployment shape — and without CORS response headers
the browser blocks the call and reports it as an opaque console error, with nothing
on the server side to explain why.

```bash
FORGEDB_CORS_ORIGINS=https://app.example,https://staging.app.example
FORGEDB_CORS_ORIGINS='*'      # a deliberately public API
```

Unset is closed: **no CORS layer is applied at all**, which is not the same as an
empty one — an empty layer would answer preflight `OPTIONS` with 200, whereas these
routes answer 405. That distinction is why the default is byte-identical to a server
built before this knob existed.

What it allows when set: methods `GET`, `POST`, `PUT`, `DELETE` (the generated router
registers no `PATCH` route), and the request headers `content-type` and
`authorization`. **Credentials mode is deliberately off** — ForgeDB auth is a bearer
token in a header, not a cookie, so nothing is auto-attached by the browser and `*`
creates no CSRF vector here. If you put cookie-based auth in front of the API, revisit
this.

The layer is applied **outside** the JWT guard, so a browser preflight — which carries
no `Authorization` header — is answered rather than rejected 401, and error responses
(401/403/422) still carry the CORS headers the page needs in order to read the status.

An unparseable value **refuses to start**, rather than serving with CORS silently
shut: the failure would otherwise surface to a developer as "the browser is blocking
me" with no server-side signal. `*` combined with explicit origins is rejected for the
same reason — it has two defensible readings.

### WebSocket routes use the same list, but the default differs

Browsers neither preflight a WebSocket handshake nor apply CORS to one, so
`/subscribe/<model>` and `/live-query/<model>` check the `Origin` header
themselves — against the **same** `FORGEDB_CORS_ORIGINS` list.

Note the deliberate asymmetry with unset config: HTTP is effectively closed
cross-origin because the *browser* blocks it, while a WebSocket handshake is **open**
because nothing enforces it. Tightening the WS default to closed would break existing
deployments, so it stays open until you set the variable.

When the list *is* set, a handshake carrying a disallowed `Origin` is refused **403
before the upgrade**. A handshake carrying **no** `Origin` is accepted: native
clients, CLI tools and tests send none, and rejecting them buys nothing
— an attacker who controls the client controls the header. Origin checking defends the
browser threat model, where the browser sets the header and the page cannot forge it.
It is not a substitute for the JWT guard, which proves *who* is calling rather than
*which page* is calling — a token-bearing page on a hostile origin passes auth.

**JWT tenant guard** (verify-only — ForgeDB verifies tokens your IdP issues, it
never issues them). Enabled when `FORGEDB_JWT_PUBKEY` or `FORGEDB_JWKS_URL` is set; if
both are set, the static PEM key is used:

| Var | Default | Purpose |
|---|---|---|
| `FORGEDB_JWT_PUBKEY` | *(unset)* | path to the IdP's PEM public (verification) key |
| `FORGEDB_JWKS_URL` | *(unset)* | JWKS endpoint; fetched at startup, and the server refuses to start if the fetch fails |
| `FORGEDB_JWKS_REFRESH_SECS` | `300` | seconds between JWKS re-fetches for key rotation; a failed refresh keeps the current keys; `0` never refreshes |
| `FORGEDB_JWT_ALGS` | `RS256` | comma-separated allowed signature algorithms (asymmetric only); a static PEM key is read as the first one; the singular `FORGEDB_JWT_ALG` is still read when this is unset |
| `FORGEDB_JWT_ISSUER` | *(unset)* | expected `iss`; a token without `iss` is rejected |
| `FORGEDB_JWT_AUDIENCE` | *(unset)* | expected `aud`; a token without `aud` is rejected |
| `FORGEDB_JWT_ALLOW_MISSING_ISSUER` | `false` | `true` accepts a token with no `iss` |
| `FORGEDB_JWT_ALLOW_MISSING_AUDIENCE` | `false` | `true` accepts a token with no `aud` |
| `FORGEDB_TENANT_CLAIM` | `tenant` | claim carrying the tenant id |
| `FORGEDB_JWT_LEEWAY` | `60` | clock-skew leeway (seconds) |

When the guard is on, `FORGEDB_TENANT` is required: the token's tenant claim is
cross-checked against it (wrong tenant → 403). See
[WHAT_V1_IS.md](./WHAT_V1_IS.md) for exactly what the auth layer does and does
not do (verify-only: no token issuance, no row-level authorization).

## Operational routes (no auth)

The router serves three ops routes **outside** the JWT guard, so load balancers
and Kubernetes probes reach them without a token:

| Route | Response | Use |
|---|---|---|
| `GET /health` | `{"status":"ok"}` | liveness — never touches the DB |
| `GET /ready` | `{"status":"ready"}` | readiness — acquires a read lock |
| `GET /metrics` | `{"model_count":N,"rows_per_model":{…},"total_rows":N}` | minimal per-model row counts |

Point your liveness probe at `/health` and your readiness probe at `/ready`.
`/metrics` is a minimal JSON scrape (not Prometheus text format in v1).

## Containers

`forgedb init` writes a ready-to-build image. The build context expects the
generated code present, so generate before building:

```bash
forgedb generate all --output ./generated
docker build -t myblog .
docker run -p 3000:3000 -v myblog-data:/data myblog
```

The generated `Dockerfile` is multi-stage:

- **builder** — `rust:1-slim`, copies manifests then sources, `cargo build
  --release --locked` (falls back to unlocked if the lockfile is absent).
- **runtime** — `debian:bookworm-slim` with only `ca-certificates` + `curl`, a
  non-root `forgedb` user (uid 10001), the binary at
  `/usr/local/bin/forgedb-server`.
- **config** — `FORGEDB_HOST=0.0.0.0`, `FORGEDB_PORT=3000`, `FORGEDB_DATA=/data`,
  `RUST_LOG=info` baked as defaults; `/data` is a `VOLUME` (never bake data into
  the image); `HEALTHCHECK` curls `/health`.

### Compose

```bash
docker compose up --build
```

The generated `docker-compose.yml` maps `3000:3000`, mounts a named
`forgedb-data` volume at `/data`, and includes the same `/health` healthcheck.
Tenancy, JSON logs, and JWT knobs are present as commented environment entries —
uncomment what you need.

## On-host (systemd — non-container)

Many operators run the binary directly under an init system. `forgedb init` emits
the symmetric on-host artifacts to the Docker path, under `deploy/`:

- `deploy/<name>.service` — a systemd unit template.
- `deploy/<name>.env` — the `EnvironmentFile` (the same `FORGEDB_*` knobs as the
  compose file).
- `deploy/README.md` — the install steps + the other-init-system notes.

Build, install, enable:

```bash
cargo build --release
sudo install -Dm755 target/release/myblog /usr/local/bin/myblog
sudo install -Dm644 deploy/myblog.env     /etc/myblog/myblog.env
sudo install -Dm644 deploy/myblog.service /etc/systemd/system/myblog.service
sudo systemctl daemon-reload
sudo systemctl enable --now myblog

systemctl status myblog
journalctl -u myblog -f      # logs (FORGEDB_LOG_FORMAT=json for JSON lines)
```

The unit runs the server as a non-root `DynamicUser` with a managed
`StateDirectory` (`/var/lib/<name>` — the on-host analogue of the container's
non-root user + `/data` VOLUME; the env file's `FORGEDB_DATA` points at it), and
`KillSignal=SIGTERM` + `TimeoutStopSec=30` let `systemctl stop` drain in-flight
requests via the graceful-shutdown path. It ships a standard hardening block
(`NoNewPrivileges`, `ProtectSystem=strict`, `PrivateTmp`, …). Edit config in
`/etc/<name>/<name>.env`, then `systemctl restart <name>`.

**Readiness:** the unit is `Type=exec` (started once the binary execs) — the
server does not `sd_notify`. Point a proxy/LB readiness check at `GET /ready`
(true socket-notify readiness is a deferred enhancement — it would need an
`sd-notify` dependency in the binary).

**One unit per data directory.** The single-writer contract holds on-host: do not
point two units at the same `FORGEDB_DATA`. For per-tenant scale-out, run one unit
per tenant — copy `<name>.service` to a systemd **template** `<name>@.service`,
set `FORGEDB_TENANT=%i` and `StateDirectory=<name>/%i`, then
`systemctl enable --now <name>@acme`.

### Other init systems

systemd is the scaffolded path. The rest follow the same shape — `exec` the
binary as a non-root user with the env from `<name>.env`, auto-restart, stop with
`SIGTERM` — and are documented, not emitted:

| Init system | Platform | Shape |
|---|---|---|
| **OpenRC** | Alpine, Gentoo | `/etc/init.d/<name>` `supervise-daemon` script + `/etc/conf.d/<name>` env |
| **runit** | Void, minimal | a `run` script `exec chpst -u <name> <binary>` (restart intrinsic) |
| **s6 / s6-rc** | minimal/embedded | a `run` script with `s6-setuidgid` |
| **launchd** | macOS | a `.plist` with `ProgramArguments` + `EnvironmentVariables` + `KeepAlive` |
| **supervisord** | any (systemd-less) | a `[program:<name>]` block: `environment=`, `autorestart=true`, `stopsignal=TERM` |
| **Windows service** | Windows | wrap the console binary with WinSW/NSSM (SIGTERM semantics differ — graceful shutdown rides Ctrl-C) |

`nohup`/`tmux`/`screen` are **not** deployment targets (no restart, no boot
persistence, no log management).

### Reverse proxy / TLS (bring your own)

The bundled-nginx model is gone. Terminate TLS and route hosts/subdomains with
nginx or Caddy in front of the bound port. Forward the `Upgrade`/`Connection`
headers so the change-feed and live-query **WebSocket** routes work,
and forward `Authorization` for the JWT guard:

```caddy
db.example.com {
    reverse_proxy 127.0.0.1:3000
}
```

```nginx
location / {
    proxy_pass http://127.0.0.1:3000;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Authorization $http_authorization;
}
```

## Multi-tenancy (process-per-tenant)

ForgeDB v1 multi-tenancy is **physical**: one generated server process serves
**one** tenant's data directory. Each tenant's data lives under
`<FORGEDB_DATA>/<tenant>/`; you run N processes behind a host/subdomain proxy
that routes each tenant to its process.

```bash
forgedb tenant create acme --root ./data   # make ./data/acme
FORGEDB_TENANT=acme FORGEDB_DATA=./data ./target/release/myblog
```

Manage tenant directories with `forgedb tenant {create,list,drop}`. This is the
v1 contract; an in-process tenant registry (one process, many tenants) is a
deferred superset. See [WHAT_V1_IS.md](./WHAT_V1_IS.md).

## Data, durability, and the single-writer contract

- The data directory is the whole database. Back it up with
  `forgedb backup create` (a lock-free full snapshot); run `forgedb backup
  --help` for the `create`/`restore`/`list` subcommands. For full/incremental
  backups **and point-in-time recovery** (recover to a precise broker offset),
  see [BACKUP_RECOVERY.md](./BACKUP_RECOVERY.md).
- Writes are crash-safe: each mutation is journaled to a per-model WAL with an
  fsync **before** columns are touched, and recovery repairs a torn tail on
  reopen.
- **One writer per data directory.** The process takes an advisory directory
  lock on open; a second writer against the same directory refuses to start
  (it does not corrupt). Do **not** point two server processes at the same
  `FORGEDB_DATA/<tenant>` dir. Concurrent *readers* are fine.

Because of the single-writer contract, scale a single tenant **vertically** (one
process) and scale **across** tenants horizontally (one process each). See
[WHAT_V1_IS.md](./WHAT_V1_IS.md) for the full durability + concurrency scope.

## Logs

Structured logging is the standard stack — `tracing` + `tracing-subscriber`
(honors `RUST_LOG`) + a `tower-http` request span per request. Text by default;
`FORGEDB_LOG_FORMAT=json` emits one JSON object per line for a log aggregator.

## Releases / prebuilt binaries

Tagging a release (`git tag v* && git push --tags`) triggers
`.github/workflows/release.yml`, which cross-builds the `forgedb` **CLI** for
Linux (x86_64/aarch64), macOS (Intel/ARM), and Windows and attaches them to a
GitHub Release. (That workflow ships the CLI; your generated *app* is built from
its own `Dockerfile` as above.) Install paths for the CLI are in
[INSTALL.md](./INSTALL.md).
