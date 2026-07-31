# Cursor ACP auth shim comparison

Four equivalent implementations of a narrow compatibility shim for T3 Code
and Cursor Agent:

- C
- Rust
- Go
- Bun compiled to a standalone executable

When `CURSOR_API_KEY` is set and the command is `acp`, the shim handles only
this redundant request locally:

```json
{"jsonrpc":"2.0","method":"authenticate","params":{"methodId":"cursor_login"},"id":"2","headers":[]}
```

Every other request and response is relayed unchanged. All commands outside
ACP mode are passed through to the real Cursor Agent.

The C and Rust implementations conservatively match T3 Code's current
serialized frame exactly. A nonmatching frame is forwarded unchanged. This
removes the JSON parser. Both are static musl executables with no runtime
library dependencies. C is built with Zig, while Rust uses the Rust musl
target. The Go and Bun implementations accept equivalent JSON with different
formatting.

The real executable defaults to `cursor-agent`. Override it with
`CURSOR_AGENT_REAL_BIN`. Never store an API key in the shim.

## Build and test

```sh
./build.sh
./test/run.sh
./bench.py
```

Build output is written to `dist/`.

## Local results

Measured on July 30, 2026 using 300 iterations and the included mock Cursor
process:

| implementation | size MiB | passthrough median ms | ACP median ms | ACP p95 ms | ACP process-tree RSS KiB |
|---|---:|---:|---:|---:|---:|
| direct mock baseline | n/a | 1.91 | 2.01 | 3.06 | 5724 |
| C | 0.02 | 2.02 | 2.18 | 3.18 | 5740 |
| Rust | 0.44 | 2.06 | 2.27 | 3.11 | 6060 |
| Go | 2.23 | 3.39 | 4.17 | 5.51 | 12296 |
| Bun compiled | 99.11 | 12.61 | 32.82 | 41.62 | 46368 |

All four also passed a live Cursor ACP check using an API key:

1. `initialize`
2. locally handled `authenticate`
3. `session/new`

No prompt was sent. C had the smallest binary. C and Rust had effectively
equivalent measured latency.
