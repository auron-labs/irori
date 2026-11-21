# Pitchfork Project Configuration

Use this reference for selected long-running services. Preserve existing daemon names, commands, and namespaces. Consult the installed version's help for less common options; this is not a complete configuration manual.

## Assign And Consume Ports

```toml
[daemons.api]
run = "mise run dev:api -- --host 0.0.0.0 --port $PORT"
port = { expect = [3000], bump = 10 }
ready_cmd = { run = "curl --max-time 2 -fsS http://127.0.0.1:$PORT/health", timeout = "30s" }

[daemons.web]
run = "mise run dev:web -- --host 0.0.0.0 --port $PORT"
depends = ["api"]
env = { API_URL = "http://127.0.0.1:{{ daemons.api.port }}" }
port = { expect = [5173], bump = 10 }
ready_cmd = { run = "curl --max-time 2 -fsS http://127.0.0.1:$PORT", timeout = "30s" }
```

The example requires tasks that forward flags and a web app that consumes `API_URL`; adapt both to the real project. Use each application's actual bind option to listen on `0.0.0.0`; `--host` is illustrative. Loopback URLs here are local probes and a server-side API connection; browser-side API URLs must use a remotely reachable address or a same-origin proxy. Account for mise, the language/package runners, Pitchfork, and curl in tool ownership. A static env `PORT` must not override the assigned value. Multiple listeners use `$PORT0`, `$PORT1`, etc.; `$PORT` aliases the first. Use finite bump limits and report applications that cannot select ports.

The CLI's `--port` is a readiness probe; assignment uses `port` configuration or `--expected-port`. Verify flags against installed help before a one-off run. [Port management](https://pitchfork.jdx.dev/guides/port-management)

## Readiness

Choose one signal that proves the intended capability. A health endpoint or database-client check is stronger than an open socket. Use the object form with an overall timeout; a probe's own timeout only bounds one attempt. For a dynamically assigned current-daemon port, use `$PORT` in `ready_cmd`.

Multiple configured checks use **any-success** semantics. If both conditions are required, combine them in one `ready_cmd`; do not add a weak port check beside a required health check. Output patterns should match actual observed startup output. [Ready checks](https://pitchfork.jdx.dev/guides/ready-checks.html)

## Lifecycle

- Use `dir` for a service outside the project root.
- Use per-daemon `mise = true` for raw commands that need project tools, or run a mise task. Do not enable integration through global config.
- `depends` names actual prerequisite daemons; propagate their resolved endpoints into the consumer's real configuration.
- Let existing hot reload own file changes. Add `watch` only for processes that need restarting.
- Add finite retries only when recovery is useful and safe.
- `auto = ["start", "stop"]` requires an already-configured shell hook. Do not install shell activation or enable boot startup incidentally.
- Avoid proxy/HTTPS CA auto-trust for local verification. Test loopback endpoints.

Use `pitchfork start <name>`, `pitchfork status <name>`, `pitchfork logs <name>`, and `pitchfork stop <name>` for the exact daemons in scope. Do not stop unrelated services with `--all`.

## Verify The Real Flow

Occupy the preferred port in a disposable environment. Start the daemon and inspect its actual selected port. Request that endpoint and verify the response belongs to the new service. Exercise the dependent consumer too. A successful probe of the occupied preferred port proves nothing about the new application. Stop the test listener and the daemons started for this check, and record failures honestly.
