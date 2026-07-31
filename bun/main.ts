#!/usr/bin/env bun

const realBin = process.env.CURSOR_AGENT_REAL_BIN || "cursor-agent";
const args = process.argv.slice(2);
const isAcp = args[0] === "acp";
const apiKey = process.env.CURSOR_API_KEY;
const hasApiKey = Boolean(apiKey);
const isAboutJson =
  args.length === 3 &&
  args[0] === "about" &&
  args[1] === "--format" &&
  args[2] === "json";

if (hasApiKey && isAboutJson) {
  const probe = Bun.spawn(
    [
      "curl",
      "--fail",
      "--silent",
      "--show-error",
      "--connect-timeout",
      "2",
      "--max-time",
      "6",
      "--header",
      "@-",
      "https://api.cursor.com/v0/me",
    ],
    {
      stdin: "pipe",
      stdout: "inherit",
      stderr: "inherit",
    },
  );
  probe.stdin.write(`Authorization: Bearer ${apiKey}\n`);
  probe.stdin.end();
  process.exit(await probe.exited);
}

if (!isAcp || !hasApiKey) {
  const child = Bun.spawn([realBin, ...args], {
    stdin: "inherit",
    stdout: "inherit",
    stderr: "inherit",
  });
  process.exit(await child.exited);
}

const child = Bun.spawn([realBin, ...args], {
  stdin: "pipe",
  stdout: "pipe",
  stderr: "inherit",
});

process.on("SIGINT", () => child.kill("SIGINT"));
process.on("SIGTERM", () => child.kill("SIGTERM"));

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function authRequestId(line: string): unknown | undefined {
  try {
    const request: unknown = JSON.parse(line);
    if (!isRecord(request)) {
      return undefined;
    }

    const params = request.params;
    if (
      request.method !== "authenticate" ||
      request.id === undefined ||
      request.id === null ||
      !isRecord(params) ||
      params.methodId !== "cursor_login"
    ) {
      return undefined;
    }

    return request.id;
  } catch {
    return undefined;
  }
}

const childOutput = (async () => {
  for await (const chunk of child.stdout) {
    process.stdout.write(chunk);
  }
})();

const decoder = new TextDecoder();
let pending = "";

function relayLine(line: string): void {
  const id = authRequestId(line);
  if (id !== undefined) {
    process.stdout.write(
      `${JSON.stringify({ jsonrpc: "2.0", id, result: {} })}\n`,
    );
    return;
  }
  child.stdin.write(line);
}

for await (const chunk of process.stdin) {
  pending += decoder.decode(chunk, { stream: true });
  let newlineIndex = pending.indexOf("\n");
  while (newlineIndex >= 0) {
    relayLine(pending.slice(0, newlineIndex + 1));
    pending = pending.slice(newlineIndex + 1);
    newlineIndex = pending.indexOf("\n");
  }
}

pending += decoder.decode();
if (pending.length > 0) {
  relayLine(pending);
}
child.stdin.end();

const [exitCode] = await Promise.all([child.exited, childOutput]);
process.exit(exitCode);
