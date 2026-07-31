# Cursor ACP API Key Shim

A small compatibility shim that lets T3 Code use Cursor Agent with
`CURSOR_API_KEY` authentication.

T3 Code currently starts Cursor Agent successfully with an API key, but two
integration details fail:

- `agent about --format json` reports `userEmail: null` for API-key auth, so T3
  Code marks the provider unauthenticated.
- T3 Code sends an additional ACP `authenticate` request for `cursor_login`.
  Cursor Agent treats it as a browser-login flow even though the API key has
  already authenticated the process.

This shim resolves the key's account identity through
[Cursor's API](https://cursor.com/docs/api) at `/v0/me`, handles the redundant
ACP request locally, and passes everything else through to the real Cursor
Agent.

## Status

This is an interim compatibility workaround for the current T3 Code and Cursor
Agent integration. Remove it when either side handles API-key-authenticated ACP
sessions without requesting browser login.

The shim does not bypass Cursor's server-side authentication. Cursor Agent still
receives and validates `CURSOR_API_KEY`.

## Quick start

Build all implementations:

```sh
./build.sh
```

Install the fastest implementation:

```sh
install -m 0755 dist/cursor-acp-auth-shim-c ~/.local/bin/t3-cursor-agent
```

In T3 Code, configure the Cursor provider instance:

1. Set **Binary Path** to the absolute path of
   `~/.local/bin/t3-cursor-agent`.
2. Add `CURSOR_API_KEY` to the provider's environment.
3. Mark the environment value **Sensitive**.
4. Save the provider and start a new thread with it.

The health probe uses `curl`, which must be available on T3 Code's `PATH`.

If `cursor-agent` is not available on T3 Code's `PATH`, also set:

```text
CURSOR_AGENT_REAL_BIN=/absolute/path/to/cursor-agent
```

The shim defaults to executing `cursor-agent`.

## Multiple Cursor accounts

Multiple T3 Code Cursor provider instances can use the same shim binary. Give
each instance its own `CURSOR_API_KEY`.

For example:

| Provider instance | Binary Path | Environment |
|---|---|---|
| Personal Cursor | `/absolute/path/to/t3-cursor-agent` | Personal `CURSOR_API_KEY` |
| Work Cursor | `/absolute/path/to/t3-cursor-agent` | Work `CURSOR_API_KEY` |

An instance without `CURSOR_API_KEY` is passed directly to Cursor Agent without
interception, so existing browser-login behavior remains unchanged.

## How it works

When T3 Code runs `about --format json` with `CURSOR_API_KEY`, the shim calls:

```text
GET https://api.cursor.com/v0/me
```

Cursor returns the API key's real `userEmail`, which T3 Code displays as the
authenticated account.

When the command is `acp` and `CURSOR_API_KEY` is present, the shim:

1. Starts the real `cursor-agent acp` process with the inherited environment.
2. Relays ACP traffic between T3 Code and Cursor Agent.
3. Handles this redundant request locally:

```json
{"jsonrpc":"2.0","method":"authenticate","params":{"methodId":"cursor_login"},"id":4294967297,"headers":[],"traceId":"0123456789abcdef0123456789abcdef","spanId":"0123456789abcdef","sampled":true}
```

4. Returns the corresponding successful ACP response.
5. Passes all subsequent traffic through unchanged.

Commands outside ACP mode are executed directly by the real Cursor Agent.

The C and Rust implementations conservatively match T3 Code's current
serialized frame, including optional tracing metadata. A nonmatching frame is
forwarded unchanged. The Go and Bun implementations accept equivalent JSON with
different formatting.

## Implementations

The repository contains equivalent implementations in:

- C, compiled as a static musl executable with Zig
- Rust, compiled against the Rust musl target
- Go
- Bun, compiled as a standalone executable

The C implementation is the recommended build. It is statically linked and adds
almost no measurable ACP overhead. It invokes the system `curl` only for the
periodic account identity probe.

## Benchmark

Measured on July 30, 2026 using 300 iterations and the included mock Cursor
process:

| Implementation | Size MiB | Passthrough median ms | ACP median ms | ACP p95 ms | ACP process-tree RSS KiB |
|---|---:|---:|---:|---:|---:|
| Direct mock baseline | n/a | 1.89 | 2.11 | 3.13 | 5680 |
| C | 0.02 | 1.99 | 2.27 | 3.05 | 5764 |
| Rust | 0.44 | 2.11 | 2.29 | 3.01 | 6084 |
| Go | 2.24 | 3.54 | 3.98 | 5.13 | 12296 |
| Bun compiled | 99.11 | 12.46 | 31.41 | 37.53 | 46432 |

C and Rust have effectively equivalent latency. C produces the smallest binary
and uses the least memory.

These are synthetic startup measurements. Cursor Agent itself dominates real
session startup, so the C and Rust implementations should feel identical in
normal use.

Run the benchmark locally:

```sh
./bench.py
```

## Build requirements

The full comparison build expects:

- Linux on x86-64 or ARM64
- Zig
- Rust and Cargo with the matching musl target
- Go
- Bun
- Python 3 for benchmarks and test assertions
- curl at runtime for API-key identity probes

Install the Rust target on x86-64:

```sh
rustup target add x86_64-unknown-linux-musl
```

On ARM64:

```sh
rustup target add aarch64-unknown-linux-musl
```

Build output is written to `dist/`.

## Verification

Run the protocol suite:

```sh
./test/run.sh
```

The suite verifies that every implementation:

- Handles `cursor_login` only when `CURSOR_API_KEY` is present
- Resolves API-key account identity through Cursor's `/v0/me` endpoint
- Preserves normal ACP behavior without an API key
- Passes non-ACP commands through unchanged
- Accepts T3 Code's traced serialized wire format

`test/live_cursor.py` performs a live ACP initialization and `session/new`
without sending a prompt. It requires `CURSOR_API_KEY` to already be present in
the environment.

## Security

- API keys are inherited from the provider environment.
- The shims do not print, persist, or embed API keys.
- The identity probe passes the authorization header to `curl` over stdin, so
  the key does not appear in process arguments.
- The C and Rust ACP matchers only check whether `CURSOR_API_KEY` is nonempty.
- Store the key in T3 Code as a Sensitive environment value.
- Do not hardcode credentials in a wrapper or commit them to this repository.

## Troubleshooting

If T3 Code still reports Cursor as unauthenticated:

1. Confirm the provider uses the installed shim's absolute path.
2. Confirm `CURSOR_API_KEY` is present on that provider instance.
3. Confirm `curl` can reach `https://api.cursor.com/v0/me`.
4. Confirm the real Cursor binary runs with `cursor-agent --version`.
5. Set `CURSOR_AGENT_REAL_BIN` explicitly if T3 Code cannot resolve it.
6. Toggle the provider off and on, or restart T3 Code once to refresh stale
   provider health.

If T3 Code changes the serialized authenticate frame, use the Go implementation
until the C and Rust matchers are updated or the compatibility shim is no longer
needed.
