#!/usr/bin/env python3

from __future__ import annotations

from collections import Counter
import json
import os


def normalized_lines(name: str) -> Counter[str]:
    value = os.environ[name]
    return Counter(
        json.dumps(json.loads(line), sort_keys=True, separators=(",", ":"))
        for line in value.splitlines()
    )


expected = normalized_lines("EXPECTED_JSON_LINES")
actual = normalized_lines("ACTUAL_JSON_LINES")
if actual != expected:
    print("expected:", expected)
    print("actual:  ", actual)
    raise SystemExit(1)

