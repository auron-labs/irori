# mise.toml Configuration Reference

Focused reference for `mise.toml` project configuration, extracted from [mise.jdx.dev](https://mise.jdx.dev/).

## File Location

mise loads project config from these paths (highest precedence last):

- `.mise.toml`
- `.mise.local.toml`
- `.config/mise.toml`
- `.config/mise.local.toml`
- `mise.toml`
- `mise.local.toml`

Files are discovered from the filesystem root down to the current directory.

## `[tools]` — Dev Tools

Specify tools and versions. mise supports multiple backends.

### Core Tools

Tools with dedicated backends in mise:

```toml
[tools]
hk      = "latest"       # git hook manager
bun     = "latest"       # core:bun backend
node    = "20"           # core:node backend
python  = "3.13"         # core:python backend
go      = "1.23"         # core:go backend
rust    = "latest"       # core:rust backend
pitchfork = "latest"     # daemon manager, only when needed
```

### npm Backend

Any npm package can be installed via the npm backend:

```toml
[tools]
"npm:wrangler"    = "latest"
"npm:vercel"      = "latest"
"npm:eslint"      = { version = "9", package_manager = "bun" }
```

The npm backend supports `aube`, `pnpm`, `bun`, and `npm` as package managers (controlled via `settings.npm.package_manager`).

### Other Backends

```toml
[tools]
"pipx:ruff"       = "latest"     # Python packages via pipx
"cargo:bat"       = "latest"     # Rust crates via cargo
"go:honnef.co/go/tools/cmd/staticcheck" = "latest"  # Go tools
"aqua:cli/cli"    = "latest"     # GitHub Releases via aqua
"asdf:some-tool"  = "latest"     # asdf plugins
```

### Tool Options

```toml
[tools]
pnpm = "10"  # a separate tool owner, when this project uses pnpm
"npm:wrangler" = { version = "latest", bun_args = "--trust" }
```

### Auto-Install

mise auto-installs missing tools. Three mechanisms:

| Mechanism | Setting | Default |
|---|---|---|
| `mise x` / `mise r` | `exec_auto_install` | true |
| Tasks (`mise run`) | `task_auto_install` | true |
| Shell command-not-found | `not_found_auto_install` | true |

Do not change global auto-install settings as part of project setup.

## `[env]` — Environment Variables

```toml
[env]
NODE_ENV = "development"
DATABASE_URL = "postgres://localhost/myapp"
```

Variables in `[env]` are loaded when mise activates. They propagate to tasks and pitchfork daemons.

### .env Files

Load a required local dotenv file explicitly with `[env]` and `_.file = ".env"`. Keep real secrets in ignored local files or the environment; never commit them. Preserve existing dotenv configuration.

## Standard Task Set

Give every project the same entrypoints, so a person or agent can bootstrap, build, run, and install it without reading its manifests. Each task wraps the project's real command and has a `description`.

| Task | Purpose | Typical command |
|---|---|---|
| `setup` | First-time bootstrap: `deps`, then Git hooks | `depends = ["deps"]`, `hk install --mise` |
| `deps` | Install every dependency the repository needs, from its lockfiles | `bun install --frozen-lockfile`, `go mod download`, `cargo fetch --locked`, `uv sync --locked` |
| `build` | Produce the distributable artifact | `go build -o bin/<name> ./cmd/<name>`, `cargo build --release`, `bun run build` |
| `run` | Run the program from source, passing arguments through | `go run ./cmd/<name>`, `cargo run --`, `bun run src/cli.ts`, `uv run <entrypoint>` |
| `dev` | Start the development server or watch mode | `bun run dev`, `pitchfork start <daemon>` |
| `test` | Run the test suite | `go test ./...`, `cargo test`, `bun test`, `uv run pytest` |
| `check` | Run every lint and format check | `hk check --all` |
| `fix` | Apply automatic lint and format fixes | `hk fix --all` |
| `install` | Build and install the program for the current user | `go build -o "$HOME/.local/bin/<name>" ./cmd/<name>`, `cargo install --locked --path .`, `bun build --compile <entry> --outfile "$HOME/.local/bin/<name>"`, `uv tool install --force .` |

- Define each task the project has a real command for, and leave out the rest: a library has no `run` or `install`, a CLI has no `dev`, and `check`/`fix` need hk or an existing lint command.
- Keep an existing task that already serves a purpose under another name instead of adding a duplicate. The exception is an `install` task that only installs dependencies: rename it to `deps`, with every `depends`, hook, CI step, and document that calls it, so `install` is free for installing the program.
- A task that is one command, or a short array of commands, stays in `mise.toml`. A task that needs shell logic (variables, conditionals, loops, cleanup) is a [file task](#file-tasks) under `.mise/tasks/`; do not write multiline scripts into `run`.
- `deps` covers every package in the repository. For several ecosystems, use a `run` array or `deps:*` tasks collected with `depends = ["deps:*"]`.
- `build` produces everything the artifact needs. When a binary embeds a web UI, build the UI first through `depends`.
- Arguments after `--` reach the last command, so `mise run run -- --help` works without extra configuration.
- `install` writes only under the user's home (`~/.local/bin`, or the Go and Cargo bin directories), without `sudo` or system paths. For a desktop app or daemon, write it as a file task with the project's real stop, copy, and restart steps. Define the task but do not run it during setup; its build half is covered by `build`. Run it as `mise run install`: `mise install` is mise's own tool installer.

```toml
[tasks.setup]
description = "Install dependencies and Git hooks"
depends = ["deps"]
run = "hk install --mise"

[tasks.deps]
description = "Install all project dependencies"
run = ["go mod download", "bun install --frozen-lockfile --cwd web"]

[tasks."build:web"]
description = "Build the embedded web UI"
dir = "web"
run = "bun run build"

[tasks.build]
description = "Build the CLI into bin/"
depends = ["build:web"]
run = "go build -o bin/tool ./cmd/tool"

[tasks.run]
description = "Run the CLI from source"
run = "go run ./cmd/tool"

[tasks.test]
description = "Run the test suite"
run = "go test ./..."

[tasks.check]
description = "Run every lint and format check"
run = "hk check --all"

[tasks.fix]
description = "Apply automatic lint and format fixes"
run = "hk fix --all"

[tasks.install]
description = "Build and install the CLI into ~/.local/bin"
depends = ["build:web"]
run = 'go build -o "$HOME/.local/bin/tool" ./cmd/tool'
```

## `[tasks]` — Task Definitions

### Trivial Tasks

```toml
[tasks]
build = "bun run build"
test  = "bun test"
lint  = "bun run lint"
check = "hk check --all"
fix   = "hk fix --all"
```

### Detailed Tasks

```toml
[tasks.check]
description = "Check the API"
run = "bun run check"
depends = ["build", "test"]
dir = "packages/api"
env = { NODE_ENV = "production" }

[tasks.build]
description = "Build the project"
run = "bun run build"
sources = ["src/**/*.ts", "package.json"]
outputs = ["dist/"]

[tasks."dev:api"]
description = "Start API dev server"
run = "bun run --watch server.ts"
```

### Task Configuration Fields

| Field | Type | Description |
|---|---|---|
| `description` | string | Human-readable description |
| `run` | string or array | Command(s) to execute |
| `depends` | string[] | Tasks that must complete before this one |
| `wait_for` | string[] | Wait for tasks if already running (doesn't start them) |
| `depends_post` | string[] | Tasks that run after this completes |
| `dir` | string | Working directory for the task |
| `env` | table | Additional env vars for this task only |
| `hide` | bool | Hide from task listings |
| `sources` | string[] | Glob patterns — task skips if outputs are newer |
| `outputs` | string[] | Glob patterns — skip condition files |
| `shell` | string | Shell to use (default: system shell) |
| `raw` | bool | Run as raw command (no shell wrapping) |

### Task Dependencies

```toml
[tasks.deps]
run = "<package manager install command>"

[tasks."dev:api"]
run = "<command that starts the API dev server>"
depends = ["deps"]          # runs deps first

[tasks."dev:worker"]
run = "<command that starts the worker>"
depends = ["deps"]           # runs deps first

[tasks.start-all]
run = [
    { task = "dev:api" },                      # wait for this
    { tasks = ["dev:worker", "dev:frontend"] }, # run these in parallel
]
```

### Source Freshness (Skip if Unchanged)

```toml
[tasks.build]
run = "bun run build"
sources = ["src/**/*.ts", "package.json"]
outputs = ["dist/"]
```

If `dist/` is newer than all files matching `sources`, the task is skipped.

### File Tasks

A task with shell logic is an executable script under `.mise/tasks/`, configured through `#MISE` header comments. Use the repository's existing task directory when it already has one.

```bash
#!/usr/bin/env bash
#MISE description="Build and install the CLI into ~/.local/bin"
#MISE depends=["build:web"]
set -euo pipefail

bin_dir="${HOME}/.local/bin"
mkdir -p "$bin_dir"
go build -o "$bin_dir/tool" ./cmd/tool

if command -v systemctl >/dev/null && systemctl --user is-active --quiet tool; then
  systemctl --user restart tool
fi
```

Saved as `.mise/tasks/install`, this is the `install` task for a CLI that also runs as a user service.

- The task name is the path below `.mise/tasks/`: a subdirectory becomes the group (`build/web` is `build:web`), `_default` names the group itself (`build/_default` is `build`), and a file extension is dropped.
- Make the file executable and start it with a shebang; `#MISE` lines take the same fields as a TOML task.
- TOML and file tasks share one namespace and can depend on each other. Define each task in one place only.
- Shell file tasks are linted by the hk `shellcheck` and `shfmt` steps like any other script.

### Watching Files

```bash
mise watch build     # re-runs on file changes (uses watchexec)
```

### Running Tasks

```bash
mise run <task>      # run a task
mise tasks           # list available tasks
mise tasks deps <t>  # show task dependencies
mise <task>          # shorthand (only if name doesn't conflict)
```

### Task Grouping

Use `:` prefix for logical groups:

```toml
[tasks."lint:eslint"]
run = "eslint ."

[tasks."lint:prettier"]
run = "prettier --check ."

[tasks.lint]
depends = ["lint:*"]   # runs all lint:* tasks
```

## `[settings]` — mise Settings

```toml
[settings]
auto_install = true
jobs = 4
```
