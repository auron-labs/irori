# Tool Ownership And Service Examples

Use only the matching pattern. Version numbers below illustrate explicit ownership; select versions compatible with the project and installed tool APIs. Do not install all examples or add hooks without selecting that concern. Git and curl are platform prerequisites in these examples; record or provision their existing project tool owner where available.

## One TypeScript Dev Server

Assumes an existing npm `dev` script accepting `--port` (for example Vite). npm comes with the declared Node runtime; Vite belongs in package.json, not mise.

```toml
# mise.toml
[tools]
node = "22"
pitchfork = "2.24.2"

[tasks.deps]
run = "npm ci"

[tasks.dev]
run = "npm run dev -- --host 0.0.0.0 --port $PORT"
```

```toml
# pitchfork.toml
[daemons.web]
run = "mise run dev"
port = { expect = [5173], bump = 10 }
ready_cmd = { run = "curl --max-time 2 -fsS http://127.0.0.1:$PORT", timeout = "30s" }
```

Run the existing dependency install when needed before startup. No shell hook is required.

## API With A Web UI

Assumes a Bun API that reads `PORT` and listens on `0.0.0.0`, and a package-local Vite frontend whose proxy configuration reads `API_URL`. Confirm these contracts in source before using the example; configure the API's actual bind setting if needed.

```toml
# mise.toml
[tools]
bun = "1.4.2"
pitchfork = "2.24.2"

[tasks.deps]
run = "bun install --frozen-lockfile"

[tasks."dev:api"]
run = "bun run server/index.ts"

[tasks."dev:web"]
run = "bun run dev:web -- --host 0.0.0.0 --port $PORT"
```

```toml
# pitchfork.toml
[daemons.api]
run = "mise run dev:api"
port = { expect = [3000], bump = 10 }
ready_cmd = { run = "curl --max-time 2 -fsS http://127.0.0.1:$PORT/health", timeout = "30s" }

[daemons.web]
run = "mise run dev:web"
depends = ["api"]
env = { API_URL = "http://127.0.0.1:{{ daemons.api.port }}" }
port = { expect = [5173], bump = 10 }
ready_cmd = { run = "curl --max-time 2 -fsS http://127.0.0.1:$PORT", timeout = "30s" }
```

A database adds an actual tool owner (or an established container runtime), an isolated data directory, a resolved port, and a consumer URL. Do not point example databases at shared `/var/lib` data or add a database to projects that do not use one.

## Go Or Rust

A CLI with no development server needs no Pitchfork. Its mise configuration declares the language toolchain and the standard tasks it has commands for:

```toml
# Go project; adapt version to go.mod
[tools]
go = "1.26"

[tasks.deps]
run = "go mod download"

[tasks.build]
run = "go build -o bin/tool ./cmd/tool"

[tasks.run]
run = "go run ./cmd/tool"

[tasks.test]
run = "go test ./..."

[tasks.install]
run = 'go build -o "$HOME/.local/bin/tool" ./cmd/tool'
```

```toml
# Rust project; preserve any rust-toolchain.toml owner
[tools]
rust = "1.98.0"

[tasks.deps]
run = "cargo fetch --locked"

[tasks.build]
run = "cargo build --release"

[tasks.run]
run = "cargo run --"

[tasks.test]
run = "cargo test"

[tasks.install]
run = "cargo install --locked --path ."
```

If the CLI serves a web UI, add Pitchfork to the tool inventory and a daemon whose real command takes `--port $PORT` or reads the injected environment. Keep `go run`/`cargo run` in a task, with one bounded readiness check. Add a watcher only if requested or already needed; do not install Air or cargo-watch for every project.

## Python Or Other Stacks

Preserve the package manager. A uv project owns uv and its Python runtime; uvicorn belongs in pyproject.toml. A daemon can run `uv run uvicorn main:app --host 0.0.0.0 --port $PORT` with the same bounded port/readiness pattern. Account separately for Redis/Postgres/client probes if actually required. No example needs committed secret values, global shell changes, or deployment.

For selected hooks, read [hk configuration](hk-config.md), add the steps for the languages present, and account for their executables. For CI, reuse the same real task commands and immutable dependency installation; preserve the existing workflow rather than adding deployment as a tooling side effect.
