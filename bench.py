#!/usr/bin/env python3

from __future__ import annotations

import os
from pathlib import Path
import statistics
import subprocess
import time

REPO = Path(__file__).resolve().parent
MOCK = REPO / "test" / "mock-agent.sh"
ITERATIONS = 300
ACP_INPUT = (
    b'{"jsonrpc":"2.0","method":"authenticate",'
    b'"params":{"methodId":"cursor_login"},"id":"2","headers":[]}\n'
)

PROGRAMS = {
    "direct": MOCK,
    "c": REPO / "dist" / "cursor-acp-auth-shim-c",
    "rust": REPO / "dist" / "cursor-acp-auth-shim-rust",
    "go": REPO / "dist" / "cursor-acp-auth-shim-go",
    "bun": REPO / "dist" / "cursor-acp-auth-shim-bun",
}


def environment(with_api_key: bool) -> dict[str, str]:
    result = os.environ.copy()
    result["CURSOR_AGENT_REAL_BIN"] = str(MOCK)
    if with_api_key:
        result["CURSOR_API_KEY"] = "test-only-key"
    else:
        result.pop("CURSOR_API_KEY", None)
    return result


def run_once(name: str, mode: str) -> float:
    program = PROGRAMS[name]
    if mode == "passthrough":
        command = [str(program), "about"]
        input_bytes = None
        env = environment(False)
    else:
        command = [str(program), "acp"]
        input_bytes = ACP_INPUT
        env = environment(name != "direct")

    start = time.perf_counter_ns()
    subprocess.run(
        command,
        input=input_bytes,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=env,
        check=True,
    )
    return (time.perf_counter_ns() - start) / 1_000_000


def benchmark(name: str, mode: str) -> tuple[float, float, float]:
    for _ in range(5):
        run_once(name, mode)
    samples = [run_once(name, mode) for _ in range(ITERATIONS)]
    samples.sort()
    p95_index = round(0.95 * (len(samples) - 1))
    return (
        statistics.median(samples),
        statistics.mean(samples),
        samples[p95_index],
    )


def process_tree(root_pid: int) -> set[int]:
    discovered = {root_pid}
    pending = [root_pid]
    while pending:
        pid = pending.pop()
        children_path = Path(f"/proc/{pid}/task/{pid}/children")
        try:
            children = {
                int(child)
                for child in children_path.read_text().split()
            }
        except (FileNotFoundError, PermissionError):
            continue
        new_children = children - discovered
        discovered.update(new_children)
        pending.extend(new_children)
    return discovered


def rss_kib(pid: int) -> int:
    try:
        status = Path(f"/proc/{pid}/status").read_text()
    except (FileNotFoundError, PermissionError):
        return 0
    for line in status.splitlines():
        if line.startswith("VmRSS:"):
            return int(line.split()[1])
    return 0


def process_tree_rss_kib(name: str) -> int:
    program = PROGRAMS[name]
    process = subprocess.Popen(
        [str(program), "acp"],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=environment(name != "direct"),
    )
    try:
        time.sleep(0.05)
        return sum(rss_kib(pid) for pid in process_tree(process.pid))
    finally:
        process.terminate()
        try:
            process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def median_process_tree_rss_kib(name: str) -> int:
    samples = [process_tree_rss_kib(name) for _ in range(7)]
    return round(statistics.median(samples))


def size_mib(path: Path) -> str:
    if path == MOCK:
        return "n/a"
    return f"{path.stat().st_size / (1024 * 1024):.2f}"


def main() -> None:
    print(
        "| implementation | size MiB | passthrough median ms | "
        "ACP median ms | ACP p95 ms | ACP tree RSS KiB |"
    )
    print("|---|---:|---:|---:|---:|---:|")
    for name, program in PROGRAMS.items():
        passthrough_median, _, _ = benchmark(name, "passthrough")
        acp_median, _, acp_p95 = benchmark(name, "acp")
        rss = median_process_tree_rss_kib(name)
        print(
            f"| {name} | {size_mib(program)} | {passthrough_median:.2f} | "
            f"{acp_median:.2f} | {acp_p95:.2f} | {rss} |"
        )


if __name__ == "__main__":
    main()
