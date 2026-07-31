#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mock_agent="$repo_dir/test/mock-agent.sh"
export PATH="$repo_dir/test/bin:$PATH"
shims=(
  "$repo_dir/dist/cursor-acp-auth-shim-c"
  "$repo_dir/dist/cursor-acp-auth-shim-rust"
  "$repo_dir/dist/cursor-acp-auth-shim-go"
  "$repo_dir/dist/cursor-acp-auth-shim-bun"
)

input=$'{"jsonrpc":"2.0","method":"initialize","id":1}\n'
input+=$'{"jsonrpc":"2.0","method":"authenticate","params":{"methodId":"cursor_login"},"id":2}\n'
input+=$'{"jsonrpc":"2.0","method":"session/new","id":"three"}\n'

expected=$'{"jsonrpc":"2.0","method":"initialize","id":1}\n'
expected+=$'{"jsonrpc":"2.0","id":2,"result":{}}\n'
expected+=$'{"jsonrpc":"2.0","method":"session/new","id":"three"}'

without_key_expected=$'{"jsonrpc":"2.0","method":"initialize","id":1}\n'
without_key_expected+=$'{"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":"Invalid params"}}\n'
without_key_expected+=$'{"jsonrpc":"2.0","method":"session/new","id":"three"}'

wire_input=$'{"jsonrpc":"2.0","method":"authenticate","params":{"methodId":"cursor_login"},"id":"2","headers":[]}\n'
wire_expected='{"jsonrpc":"2.0","id":"2","result":{}}'
traced_wire_input=$'{"jsonrpc":"2.0","method":"authenticate","params":{"methodId":"cursor_login"},"id":"2","headers":[],"traceId":"0123456789abcdef0123456789abcdef","spanId":"0123456789abcdef","sampled":true}\n'

for shim in "${shims[@]}"; do
  name="$(basename "$shim")"

  output="$(
    printf '%s' "$input" |
      CURSOR_AGENT_REAL_BIN="$mock_agent" \
        CURSOR_API_KEY="test-only-key" \
        "$shim" acp
  )"
  if ! EXPECTED_JSON_LINES="$expected" \
    ACTUAL_JSON_LINES="$output" \
    "$repo_dir/test/assert_json_lines.py"; then
    printf 'FAIL: %s did not stub cursor_login\n' "$name" >&2
    exit 1
  fi

  output="$(
    printf '%s' "$wire_input" |
      CURSOR_AGENT_REAL_BIN="$mock_agent" \
        CURSOR_API_KEY="test-only-key" \
        "$shim" acp
  )"
  if ! EXPECTED_JSON_LINES="$wire_expected" \
    ACTUAL_JSON_LINES="$output" \
    "$repo_dir/test/assert_json_lines.py"; then
    printf 'FAIL: %s did not handle T3 wire format\n' "$name" >&2
    exit 1
  fi

  output="$(
    printf '%s' "$traced_wire_input" |
      CURSOR_AGENT_REAL_BIN="$mock_agent" \
        CURSOR_API_KEY="test-only-key" \
        "$shim" acp
  )"
  if ! EXPECTED_JSON_LINES="$wire_expected" \
    ACTUAL_JSON_LINES="$output" \
    "$repo_dir/test/assert_json_lines.py"; then
    printf 'FAIL: %s did not handle traced T3 wire format\n' "$name" >&2
    exit 1
  fi

  output="$(
    printf '%s' "$input" |
      env -u CURSOR_API_KEY \
        CURSOR_AGENT_REAL_BIN="$mock_agent" \
        "$shim" acp
  )"
  if ! EXPECTED_JSON_LINES="$without_key_expected" \
    ACTUAL_JSON_LINES="$output" \
    "$repo_dir/test/assert_json_lines.py"; then
    printf 'FAIL: %s changed ACP without an API key\n' "$name" >&2
    exit 1
  fi

  output="$(
    CURSOR_AGENT_REAL_BIN="$mock_agent" \
      CURSOR_API_KEY="test-only-key" \
      "$shim" models
  )"
  if [[ "$output" != "models" ]]; then
    printf 'FAIL: %s changed a non-ACP command\n' "$name" >&2
    exit 1
  fi

  output="$(
    CURSOR_AGENT_REAL_BIN="$mock_agent" \
      CURSOR_API_KEY="test-only-key" \
      "$shim" about --format json
  )"
  if [[ "$(jq -r '.userEmail' <<< "$output")" != "person@example.com" ]]; then
    printf 'FAIL: %s did not resolve API-key account identity\n' "$name" >&2
    exit 1
  fi

  output="$(
    env -u CURSOR_API_KEY \
      CURSOR_AGENT_REAL_BIN="$mock_agent" \
      "$shim" about --format json
  )"
  if [[ "$output" != "about --format json" ]]; then
    printf 'FAIL: %s changed the health probe without an API key\n' "$name" >&2
    exit 1
  fi

  printf 'PASS: %s\n' "$name"
done
