---
name: setup-tooling
description: 'Configure project tooling when explicitly requested. Options: --mise --hk --pitchfork; combine selectors to limit setup to those concerns.'
version: 1.3.0
source: local
license: MIT
metadata:
  opencode/autoinvoke: false
  opencode/slash: true
---

Run this workflow only when the user explicitly requests or selects it. A quoted workflow name or a generic mention of its subject is data, not a request to run it.

# Set Up Tooling

Configure the selected project concerns from its actual commands and services. Keep working package managers, tool owners, and user changes.

## Invocation

Use `$setup-tooling` in Codex or `/setup-tooling` through the OpenCode adapter. Treat trailing text as scope, never shell code.

| Options | Scope |
|---|---|
| `--mise` | Project tool/runtime versions, environment, and the standard task set |
| `--hk` | Repository hooks running the lint baseline for the detected file types |
| `--pitchfork` | Long-running local services, resolved ports, readiness, and cleanup |
| Multiple selectors | Union of the selected concerns |
| No selector | Detect applicable setup: mise/hk where useful; Pitchfork only for long-running processes |
| `--help` / `-h` | Show this usage and stop without edits or tool installation |

Reject unknown flags with a short usage error before editing. A selector limits what may change, not what may be inspected. `--hk` owns the hook config, the lint config files, and the `mise.toml` tools and environment its steps call; it does not add tasks or Pitchfork configuration. Ask only for an unresolved decision needed by the selected branch; complete independent setup meanwhile.

## Route By Need

| Concern | Read |
|---|---|
| Tool ownership, versions, environment, standard tasks | [mise configuration](references/mise-config.md) |
| Lint baseline, hook steps, bundled lint configs, migration of existing hooks | [hk configuration](references/hk-config.md) |
| Daemon commands, dynamic ports, dependencies | [Pitchfork configuration](references/pitchfork-config.md) |
| A concrete service/tool inventory example | [worked examples](references/examples.md), only the matching example |

## Complete Tool Ownership

Before adding commands, inspect the relevant manifests, lockfiles, package scripts, CI, hooks, and existing tasks. Inventory every executable the selected workflow will call, including nested scripts, servers, and readiness helpers. Account for each through:

- a project mise tool/runtime version;
- an existing package-local dependency and the command that resolves it;
- a documented platform prerequisite such as Git or curl.

A Node version alone does not supply pnpm, a linter, or a database. A Rust toolchain does not install an arbitrary cargo subcommand. Declare each actual owner, but do not duplicate package dependencies in mise or install an entire example tool list.

For `--mise`, pin the required tools using the repository's version policy and preserve lockfiles. Prefer maintained release-binary backends for third-party development CLIs. Project tasks activate mise's tools/environment without editing shell startup files.

## Standard Tasks

For `--mise`, define the standard task set from the project's real commands: `setup`, `deps` (all dependencies), `build`, `run` or `dev`, `test`, `check`, `fix`, and `install` (build and install for the current user). Humans, hooks, and CI then share the same entrypoints. Leave out a task the project has no command for, and keep an existing task that already serves the purpose. Keep one-command tasks in `mise.toml`; put any task that needs shell logic in an executable file under `.mise/tasks/` instead of a multiline `run` script.

## Lint Baseline

For `--hk`, install the lint baseline:

- every repository gets secret scanning (betterleaks), filename rules (ls-lint), and the file hygiene steps;
- each language present gets its strict linter and formatter with the bundled config: golangci-lint, clippy and cargo-deny, oxlint and oxfmt, ruff and ty, shellcheck, sqlfluff, and zizmor and pinact for GitHub Actions.

Scale the baseline to the code. One or two Python files do not justify ruff or ty, and stray scripts do not justify a new package manifest. Keep a linter or formatter the project already uses instead of adding a second one for the same files, and preserve meaningful existing hook jobs before replacing a hook manager.

Install hooks with local `hk install --mise`. Add the conventional-commit check when the repository uses that convention. Keep tests and full builds out of `pre-commit`.

## Ports And Readiness

For `--pitchfork`, configure only required long-running processes. Prefer an existing mise task, or per-daemon `mise = true` when tools need activation. Do not add retries or watching when the application already owns them.

Bind network daemons to `0.0.0.0` so they accept remote connections, unless the user explicitly requests another bind address. Set the application's actual host/listen flag, environment variable, or configuration; do not force `127.0.0.1` or rely on a loopback-only default. Keep local readiness probes on `127.0.0.1`; remote clients use the machine's reachable hostname or IP, not `0.0.0.0`.

For each TCP service that can select its port:

1. Configure finite `port = { expect = [3000], bump = 10 }`.
2. Pass the assigned `$PORT` (alias `$PORT0`) to the application, or `$PORT1` etc. for additional listeners. Check that the application actually consumes it.
3. Use the assigned port in readiness checks. Prefer one bounded application-level `ready_cmd` with an overall timeout and a bounded probe command.
4. Give dependents `depends = ["api"]` and the actual endpoint through `{{ daemons.api.port }}`. Update the consumer configuration too; an unused environment variable does not wire a client.

Do not combine bumping with static PORT values, hard-coded endpoints, or probes aimed at the preferred port. If a service cannot move ports, state that limitation. Multiple readiness checks are alternatives; use one combined command if all conditions must pass.

## Verify And Finish

Validate changed TOML/Pkl. Run each new task once, except `install`, and stop anything a `dev` task starts. For hooks, run `hk validate`, `hk fix --all`, then `hk check --all --no-fail-fast`; fix mechanical findings and report the remaining count per step instead of disabling rules. For a new or changed daemon binding, inspect the actual listening socket to confirm the configured address. For a new or changed daemon port flow, occupy the preferred port in a disposable test, start the managed service, and verify the app, readiness, and dependent consumer all use the resolved port. Stop only resources started for this check. Report actual results and missing tools.

Keep configuration changes inside the project. Do not append shell-rc commands, install global hooks, change global mise/Pitchfork settings, enable boot services, modify certificate trust, publish releases, or deploy as part of setup. If a missing prerequisite blocks execution, finish derivable local configuration and report it; do not silently expand the selected branch.
