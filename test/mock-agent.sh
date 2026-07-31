#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" != "acp" ]]; then
  printf '%s\n' "$*"
  exit 0
fi

while IFS= read -r line; do
  if [[ "$line" == *'"method":"authenticate"'* ]] &&
    [[ "$line" == *'"methodId":"cursor_login"'* ]]; then
    printf '%s\n' \
      '{"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":"Invalid params"}}'
  else
    printf '%s\n' "$line"
  fi
done

