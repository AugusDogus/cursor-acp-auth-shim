#!/usr/bin/env python3

from __future__ import annotations

import json
import os
from pathlib import Path
import select
import subprocess
import sys


TIMEOUT_SECONDS = 20


def request(
    process: subprocess.Popen[str],
    request_id: str,
    method: str,
    params: object,
) -> object:
    if process.stdin is None or process.stdout is None:
        raise RuntimeError("Cursor process pipes are unavailable")

    process.stdin.write(
        json.dumps(
            {
                "jsonrpc": "2.0",
                "method": method,
                "params": params,
                "id": request_id,
                "headers": [],
            },
            separators=(",", ":"),
        )
        + "\n"
    )
    process.stdin.flush()

    while True:
        readable, _, _ = select.select(
            [process.stdout],
            [],
            [],
            TIMEOUT_SECONDS,
        )
        if not readable:
            raise TimeoutError(f"Cursor did not answer {method}")

        line = process.stdout.readline()
        if line == "":
            raise RuntimeError(f"Cursor exited while handling {method}")
        message = json.loads(line)
        if message.get("id") != request_id:
            continue
        if "error" in message:
            raise RuntimeError(f"{method} failed: {message['error']}")
        return message.get("result")


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit(f"usage: {sys.argv[0]} SHIM")
    if not os.environ.get("CURSOR_API_KEY"):
        raise SystemExit("CURSOR_API_KEY must be set")

    shim = Path(sys.argv[1]).resolve()
    process = subprocess.Popen(
        [str(shim), "acp"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=os.environ,
    )

    try:
        request(
            process,
            "1",
            "initialize",
            {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {
                        "readTextFile": False,
                        "writeTextFile": False,
                    },
                    "terminal": False,
                },
                "clientInfo": {
                    "name": "cursor-acp-auth-shim-live-test",
                    "version": "0.0.0",
                },
            },
        )
        request(
            process,
            "2",
            "authenticate",
            {"methodId": "cursor_login"},
        )
        session = request(
            process,
            "3",
            "session/new",
            {
                "cwd": str(Path.cwd()),
                "mcpServers": [],
            },
        )
        if not isinstance(session, dict) or not isinstance(
            session.get("sessionId"),
            str,
        ):
            raise RuntimeError("session/new did not return a session ID")
        print(f"PASS live Cursor ACP: {shim.name}")
    finally:
        if process.stdin is not None:
            process.stdin.close()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.terminate()
            process.wait(timeout=5)


if __name__ == "__main__":
    main()
