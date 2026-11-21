# hk Configuration And Lint Baseline

`hk` runs Git hooks and the `check`/`fix` commands. `mise.toml` owns `hk` and every tool its steps call. Selecting hk means installing the lint baseline below: repository hygiene for every project, plus strict linting for each language the repository actually contains.

## Procedure

1. List the repository's files with `git ls-files -co --exclude-standard` and match them against [Language Steps](#language-steps). Ignored, vendored, and generated files do not count.
2. Start `hk.pkl` from [`../assets/hk/hk.pkl`](../assets/hk/hk.pkl), which holds the [always-on steps](#always-on-steps) and the hooks. For an existing `hk.pkl`, add the missing steps and keep its own steps and hooks.
3. Add one `["name"] = Builtins.name` line per matching language step, keeping the mapping sorted.
4. Copy each needed config from `../assets/lint/` to its destination. Create a config only when that tool has none yet, in any filename or manifest section it reads (`[tool.ruff]` in `pyproject.toml`, a `stylelint` key in `package.json`, `.gitleaks.toml` for betterleaks). An existing config stays authoritative.
5. Add the tools and environment to `mise.toml` as described in [mise Entries](#mise-entries).
6. Install the hooks and verify as described in [Verification](#verification).

hk reads `hk.pkl` or `.config/hk.pkl`; `hk.local.pkl` is an uncommitted local override.

## Always-On Steps

| Steps | mise tools | Config asset → destination |
|---|---|---|
| `betterleaks` | `betterleaks` | `betterleaks.toml` → `.betterleaks.toml` |
| `ls_lint` | `ls-lint` | `ls-lint.yml` → `.ls-lint.yml` |
| `pkl_format` | `pkl` | |
| `tombi_format` | `tombi` | |
| `byte_order_marker`, `check_added_large_files`, `check_case_conflict`, `check_executables_have_shebangs`, `check_merge_conflict`, `check_symlinks`, `detect_private_key`, `fix_smart_quotes`, `mixed_line_ending`, `newlines`, `trailing_whitespace` | `hk` | |

- `.ls-lint.yml`: keep the rules for extensions the repository has, and add its generated or vendored directories to `ignore`. ls-lint walks the whole tree and does not read `.gitignore`.
- `.betterleaks.toml`: the allowlist exempts only the generic-password rule in test fixtures. Extend its paths to the project's fixture layout rather than disabling rules.
- Also copy `editorconfig` → `.editorconfig`, which the formatters read for indentation. Keep `[*]` and the sections whose extensions the repository has; the shell section also covers extensionless file tasks under `.mise/tasks/`.

## Language Steps

| Detect | Steps | mise tools | Config asset → destination |
|---|---|---|---|
| `go.mod` | `go_fmt`, `golangci_lint`, `golangci_lint_fmt`, `gomod_tidy` | `go`, `golangci-lint` | `golangci.yml` → `.golangci.yml` |
| `Cargo.toml` | `cargo_fmt`, `cargo_check`, `cargo_clippy`, `cargo_deny` | `rust`, `cargo-deny` | `clippy.toml` → `clippy.toml`; `deny.toml` → `.cargo/deny.toml`; `cargo-lints.toml` → merged into `Cargo.toml` |
| `package.json` or `tsconfig.json` | `ox_lint`, `oxfmt`, `sort_package_json` | `node`, the package manager, `npm:sort-package-json` | `oxlint.config.ts`, `oxfmt.config.ts` → beside `package.json` |
| `*.css` in a JavaScript package | `stylelint` | | `stylelint.config.mjs` → beside `package.json` |
| Three or more `*.py` files | `ruff`, `ruff_format`, `ty` | `ruff`, `ty` | `ruff.toml` → `ruff.toml` |
| `*.sh`, or shell scripts under `.mise/tasks/` | `shellcheck`, `shfmt` | `shellcheck`, `shfmt` | `shellcheckrc` → `.shellcheckrc` |
| `*.sql` | `sql_fluff` | `pipx:sqlfluff` | `sqlfluff` → `.sqlfluff` |
| `Dockerfile`, `Dockerfile.*` | `hadolint` | `hadolint` | |
| `compose.y(a)ml`, `docker-compose.y(a)ml` | `dclint` | `npm:dclint` | `dclintrc` → `.dclintrc` |
| `.github/workflows/*.y(a)ml` | `pinact_update`, `zizmor` | `pinact`, `zizmor` | `pinact.yaml` → `.pinact.yaml` |

A repository with only one or two Python files gets no Python steps and no `ruff` or `ty` tools, unless it already configures them.

When a language already has a linter or formatter in use (ESLint, Biome, Prettier, Black, mypy), keep it and wire its hk builtin instead of the step above. Do not run two formatters over the same files. `hk builtins` lists the available names.

### Go

`.golangci.yml` uses the golangci-lint v2 schema: the standard linters plus error wrapping, context, security, and style checks, with `gofumpt` and `goimports` formatting.

### Rust

- Merge `cargo-lints.toml` into `Cargo.toml` as `[lints.clippy]`. In a workspace root, use `[workspace.lints.clippy]` and set `lints.workspace = true` in each member. Existing lint levels in the manifest win.
- Merge `clippy.toml` and `deny.toml` key by key when the project already has them; existing values win.
- The policy denies `unwrap`, `expect`, `panic`, debug output, and `#[allow]`. A binary that prints to the terminal needs one narrow exception for `print_stdout`/`print_stderr`; give it a comment stating the reason.
- Add the project's own acronyms to `doc-valid-idents` and extend the license allowlist only for licenses the project accepts.

### JavaScript And TypeScript

- Install the linters as devDependencies of the package that owns the code, using its package manager: `oxlint`, `oxfmt`, and `ultracite` (plus `stylelint` and `stylelint-config-standard` for CSS). Do not create a `package.json` only to lint stray scripts.
- Name the config files `.ts` when `package.json` sets `"type": "module"`, otherwise `.mts`. They load natively on Node 22.18 or newer; raise an older project Node pin and report it.
- Run the steps through the package runner so the package-local binaries resolve:

```pkl
["ox_lint"] = (Builtins.ox_lint) {
  prefix = List("bun", "run", "--")
}
["oxfmt"] = (Builtins.oxfmt) {
  prefix = List("bun", "run", "--")
}
["stylelint"] = (Builtins.stylelint) {
  prefix = List("bun", "run", "--")
}
```

Use `List("pnpm", "exec")` for pnpm and `List("npx", "--no-install")` for npm. When the package lives in a subdirectory such as `web/`, add `dir = "web"` to each of these steps and keep the config files in that directory.

`oxfmt` also formats JSON, YAML, Markdown, and CSS. The bundled config leaves TOML to tombi and `package.json` ordering to `sort_package_json`.

### Python

`ruff.toml` adds import sorting, bugbear, pyupgrade, and simplification rules to ruff's defaults. `ty` resolves third-party imports from the project's virtual environment, so install the project's dependencies before checking.

### SQL

Set `dialect` in `.sqlfluff` to the project's database (`postgres`, `sqlite`, `mysql`, …); the asset's `ansi` is a placeholder.

### Docker Compose

`.dclintrc` makes dclint require double-quoted ports, matching what YAML formatters write. Without it, dclint's fixer and `oxfmt` rewrite each other's quotes.

### GitHub Actions

`pinact_update` pins every action to a commit SHA, at the newest release that is at least seven days old. It calls the GitHub API; set `GITHUB_TOKEN` when rate limits interfere. `zizmor` audits workflows for injection, excessive permissions, and credential persistence.

## mise Entries

Add exactly the tools the selected steps call, using the names in the tables. Follow the repository's version policy; without one, record resolved versions with `mise use --pin <tool>@latest`. Language runtimes the project already pins stay as they are.

```toml
[tools]
betterleaks = "1.10.0"
hk = "2.12.0"
ls-lint = "2.3.2"
pkl = "0.33.0"
tombi = "1.11.1"

[env]
BETTERLEAKS_CONFIG = "{{ config_root }}/.betterleaks.toml"
```

`BETTERLEAKS_CONFIG` is required: hk passes betterleaks individual files, so it does not discover the repository's config on its own. Point it at the existing config file when the project already has one.

Set both package URLs at the top of `hk.pkl` to the hk version pinned in `mise.toml`.

Install hooks for this repository only:

```bash
hk install --mise
```

`--mise` wraps hooks in `mise x`, so they use the pinned tools and `[env]`. Do not run `hk install --global` unless the user explicitly asks for a user-level Git config change.

## Hooks

The asset defines `pre-commit` (fixes staged files, stashing unstaged changes), `commit-msg`, and the `check` and `fix` commands over the same steps. Keep tests and full builds out of `pre-commit`; put a slow gate the project already relies on in `pre-push`.

Keep the `commit-msg` conventional-commit step when the repository uses that convention or release automation that depends on it; otherwise remove the hook. For a stricter type or scope policy, use an existing tool such as commitlint or cocogitto and pin it in `mise.toml`.

## Lefthook Migration

When a repo already uses Lefthook:

1. Read `lefthook.yml`, `.lefthook.yml`, or `.config/lefthook.yml` and preserve every meaningful hook job.
2. Convert jobs into `hk.pkl` steps under the same Git hook names.
3. Replace `{staged_files}` with `{{files}}` when the step should receive hk's filtered file list.
4. Replace Lefthook's `stage_fixed: true` with hk hook/step `stage` behavior and `fix = true` where appropriate.
5. Add `stash = "git"` for pre-commit fixers when partial commits should be protected.
6. Remove Lefthook config files, package scripts such as `lefthook install`, `lefthook` entries in `mise.toml`, and stale docs/CI references after `hk validate` passes.

## Verification

```bash
hk validate
hk fix --all
hk check --all --no-fail-fast
```

`hk fix --all` applies formatting and safe fixes across the tree. Repeat it until a run changes nothing, because a lint fix can leave new formatting work. Keep that diff free of hand edits so it can be reviewed as mechanical. `--no-fail-fast` reports every failing step in one run.

Resolve the remaining findings when they are mechanical. For the rest, leave the baseline in place and report the count per step; do not disable rules, add blanket ignores, or lower severities to reach a clean run. A rule that genuinely conflicts with the project's purpose gets one narrow, commented exception in that tool's config.

To exercise the commit hook, write a conventional commit header to a temporary file and run `hk run commit-msg <file>`.
