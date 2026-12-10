import { spawn, spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { StringDecoder } from "node:string_decoder";
import { fileURLToPath } from "node:url";

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

export const SIGNAL_GRACE_MS = 500;

export const MACOS_TAIL_LANES = [
  {
    name: "rust",
    steps: [
      {
        name: "sqlcipher",
        justCommand: "node harness/sqlcipher/check.mjs",
        build: () => ["node", ["harness/sqlcipher/check.mjs"]],
      },
      {
        name: "generated-files",
        justCommand: "node harness/generated-files/check.mjs",
        build: () => ["node", ["harness/generated-files/check.mjs"]],
      },
      {
        name: "test-diff-macos",
        justCommand: '"{{just_executable()}}" test-diff-macos {{quote(base)}}',
        build: (justExecutable, base) => [
          justExecutable,
          ["test-diff-macos", base],
        ],
      },
      {
        name: "macos-rust-app",
        justCommand:
          "node harness/ci/slow-tests.mjs {{quote(base)}} node 'apps/desktop/tests/*.test.mjs' --macos-rust-app",
        build: (_, base) => [
          "node",
          [
            "harness/ci/slow-tests.mjs",
            base,
            "node",
            "apps/desktop/tests/*.test.mjs",
            "--macos-rust-app",
          ],
        ],
      },
    ],
  },
  {
    name: "macos-only",
    steps: [
      {
        name: "macos-only",
        justCommand:
          "node harness/ci/slow-tests.mjs {{quote(base)}} node 'apps/desktop/tests/*.test.mjs' --macos-only",
        build: (_, base) => [
          "node",
          [
            "harness/ci/slow-tests.mjs",
            base,
            "node",
            "apps/desktop/tests/*.test.mjs",
            "--macos-only",
          ],
        ],
      },
    ],
  },
  {
    name: "node-fast",
    steps: [
      {
        name: "tsc-violations",
        justCommand: "node harness/tsc-violations/check.mjs",
        build: () => ["node", ["harness/tsc-violations/check.mjs"]],
      },
      {
        name: "macos-hooks",
        justCommand:
          "node harness/ci/slow-tests.mjs {{quote(base)}} node 'harness/claude-hooks/tests/*.test.mjs' --macos-hooks",
        build: (_, base) => [
          "node",
          [
            "harness/ci/slow-tests.mjs",
            base,
            "node",
            "harness/claude-hooks/tests/*.test.mjs",
            "--macos-hooks",
          ],
        ],
      },
    ],
  },
];

export const macosTailCommands = () =>
  MACOS_TAIL_LANES.flatMap((lane) =>
    lane.steps.map((step) => step.justCommand),
  );

const toBuffer = (chunk) =>
  typeof chunk === "string" ? Buffer.from(chunk, "utf8") : chunk;

export const decodeChunks = (chunks) =>
  chunks.length === 0
    ? ""
    : Buffer.concat(chunks.map(toBuffer)).toString("utf8");

export const parseProcessTable = (output) =>
  String(output ?? "")
    .split("\n")
    .map((line) => /^\s*(\d+)\s+(\d+)\s*$/u.exec(line))
    .filter((match) => match !== null)
    .map((match) => ({ pid: Number(match[1]), ppid: Number(match[2]) }))
    .filter(
      ({ pid, ppid }) =>
        Number.isSafeInteger(pid) &&
        pid > 0 &&
        Number.isSafeInteger(ppid) &&
        ppid >= 0,
    );

export const descendantPidsPostOrder = (rootPid, table) => {
  const childrenByParent = new Map();
  for (const row of table) {
    const list = childrenByParent.get(row.ppid) ?? [];
    list.push(row.pid);
    childrenByParent.set(row.ppid, list);
  }
  const ordered = [];
  const visited = new Set([rootPid]);
  const visit = (parentPid) => {
    for (const childPid of childrenByParent.get(parentPid) ?? []) {
      if (visited.has(childPid)) continue;
      visited.add(childPid);
      visit(childPid);
      ordered.push(childPid);
    }
  };
  visit(rootPid);
  return ordered;
};

const readProcessTable = () => {
  const listed = spawnSync("ps", ["-A", "-o", "pid=,ppid="], {
    encoding: "utf8",
  });
  return listed.status === 0 ? parseProcessTable(listed.stdout) : [];
};

const defaultKillPid = (pid, signal) => {
  try {
    process.kill(pid, signal);
  } catch (error) {
    if (error.code !== "ESRCH") throw error;
  }
};

export const killProcessTree = (
  rootPid,
  signal,
  { listProcesses = readProcessTable, killPid = defaultKillPid } = {},
) => {
  const targets = [
    ...descendantPidsPostOrder(rootPid, listProcesses()),
    rootPid,
  ];
  for (const pid of targets) {
    killPid(pid, signal);
  }
  return targets;
};

const drainStreamDelta = (chunks, flushedCount, decoder, finalize) => {
  const pending = chunks.slice(flushedCount);
  let text =
    pending.length === 0
      ? ""
      : decoder.write(Buffer.concat(pending.map(toBuffer)));
  if (finalize) {
    text += decoder.end();
  }
  return { text, nextCount: chunks.length };
};

const flushStep = (laneName, stepName, outcome, { stdout, stderr }) => {
  const seconds = (outcome.durationMs / 1000).toFixed(1);
  const header = `[gate-macos-tail:${laneName}/${stepName}] status=${outcome.status} (${seconds}s)\n`;
  stdout.write(`${header}${outcome.stdout}`);
  if (outcome.stderr !== "") stderr.write(outcome.stderr);
};

const flushInterruptedEntry = (entry, signal, { stdout, stderr }) => {
  const stdoutDelta = drainStreamDelta(
    entry.stdoutChunks,
    entry.flushedStdoutCount,
    entry.stdoutDecoder,
    false,
  );
  const stderrDelta = drainStreamDelta(
    entry.stderrChunks,
    entry.flushedStderrCount,
    entry.stderrDecoder,
    false,
  );
  entry.flushedStdoutCount = stdoutDelta.nextCount;
  entry.flushedStderrCount = stderrDelta.nextCount;
  entry.flushedStdoutText += stdoutDelta.text;
  entry.flushedStderrText += stderrDelta.text;
  if (!entry.headerPrinted) {
    entry.headerPrinted = true;
    const seconds = ((Date.now() - entry.started) / 1000).toFixed(1);
    const header = `[gate-macos-tail:${entry.lane}/${entry.step}] interrupted=${signal} (${seconds}s)\n`;
    stdout.write(`${header}${stdoutDelta.text}`);
  } else if (stdoutDelta.text !== "") {
    stdout.write(stdoutDelta.text);
  }
  if (stderrDelta.text !== "") stderr.write(stderrDelta.text);
};

const flushRemainingTail = (entry, outcome, { stdout, stderr }) => {
  const stdoutDelta = drainStreamDelta(
    entry.stdoutChunks,
    entry.flushedStdoutCount,
    entry.stdoutDecoder,
    true,
  );
  const stderrDelta = drainStreamDelta(
    entry.stderrChunks,
    entry.flushedStderrCount,
    entry.stderrDecoder,
    true,
  );
  entry.flushedStdoutCount = stdoutDelta.nextCount;
  entry.flushedStderrCount = stderrDelta.nextCount;
  entry.flushedStdoutText += stdoutDelta.text;
  entry.flushedStderrText += stderrDelta.text;
  let extraStdout = stdoutDelta.text;
  let extraStderr = stderrDelta.text;
  if (
    outcome.stdout.length > entry.flushedStdoutText.length &&
    outcome.stdout.startsWith(entry.flushedStdoutText)
  ) {
    extraStdout += outcome.stdout.slice(entry.flushedStdoutText.length);
  }
  if (
    outcome.stderr.length > entry.flushedStderrText.length &&
    outcome.stderr.startsWith(entry.flushedStderrText)
  ) {
    extraStderr += outcome.stderr.slice(entry.flushedStderrText.length);
  }
  if (extraStdout !== "") stdout.write(extraStdout);
  if (extraStderr !== "") stderr.write(extraStderr);
};

export const spawnBuffered = (command, args, cwd, tracker) =>
  new Promise((resolveRun) => {
    const started = Date.now();
    const child = spawn(command, args, {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    });
    tracker?.setCancel((signal) => {
      if (
        child.pid !== undefined &&
        child.exitCode === null &&
        child.signalCode === null
      ) {
        killProcessTree(child.pid, signal);
      }
    });
    const stdoutChunks = [];
    const stderrChunks = [];
    child.stdout?.on("data", (chunk) => {
      stdoutChunks.push(chunk);
      tracker?.pushStdout(chunk);
    });
    child.stderr?.on("data", (chunk) => {
      stderrChunks.push(chunk);
      tracker?.pushStderr(chunk);
    });
    child.on("error", (error) => {
      resolveRun({
        status: 1,
        stdout: decodeChunks(stdoutChunks),
        stderr: `${decodeChunks(stderrChunks)}${error.message}\n`,
        durationMs: Date.now() - started,
      });
    });
    child.on("close", (code, signal) => {
      resolveRun({
        status: signal !== null ? 1 : (code ?? 1),
        stdout: decodeChunks(stdoutChunks),
        stderr: decodeChunks(stderrChunks),
        durationMs: Date.now() - started,
      });
    });
  });

export const runMacosTail = async (
  root,
  justExecutable,
  base,
  runner = spawnBuffered,
  lanes = MACOS_TAIL_LANES,
  options = {},
) => {
  const {
    stdout = process.stdout,
    stderr = process.stderr,
    handleSignals = false,
    signalSource = process,
    signalGraceMs = SIGNAL_GRACE_MS,
  } = options;
  const io = { stdout, stderr };
  const active = new Set();
  let interrupted;
  let graceTimer;
  const signalHandlers = [];
  if (handleSignals) {
    for (const signal of ["SIGTERM", "SIGINT"]) {
      const handler = () => {
        if (interrupted !== undefined) return;
        interrupted = signal;
        for (const entry of active) {
          entry.cancel?.(signal);
          flushInterruptedEntry(entry, signal, io);
        }
        if (active.size > 0 && signalGraceMs > 0) {
          graceTimer = setTimeout(() => {
            for (const entry of active) {
              entry.cancel?.("SIGKILL");
            }
          }, signalGraceMs);
          graceTimer.unref?.();
        }
      };
      signalHandlers.push([signal, handler]);
      signalSource.on(signal, handler);
    }
  }
  try {
    const results = await Promise.all(
      lanes.map(async (lane) => {
        for (const step of lane.steps) {
          if (interrupted !== undefined) {
            return { lane: lane.name, ok: false };
          }
          const [command, args] = step.build(justExecutable, base);
          const entry = {
            lane: lane.name,
            step: step.name,
            started: Date.now(),
            stdoutChunks: [],
            stderrChunks: [],
            stdoutDecoder: new StringDecoder("utf8"),
            stderrDecoder: new StringDecoder("utf8"),
            flushedStdoutCount: 0,
            flushedStderrCount: 0,
            flushedStdoutText: "",
            flushedStderrText: "",
            headerPrinted: false,
            cancel: undefined,
          };
          const tracker = {
            pushStdout: (chunk) => entry.stdoutChunks.push(chunk),
            pushStderr: (chunk) => entry.stderrChunks.push(chunk),
            setCancel: (fn) => {
              entry.cancel = fn;
            },
          };
          active.add(entry);
          const outcome = await runner(command, args, root, tracker);
          active.delete(entry);
          if (!entry.headerPrinted) {
            entry.headerPrinted = true;
            flushStep(lane.name, step.name, outcome, io);
          } else {
            flushRemainingTail(entry, outcome, io);
          }
          if (outcome.status !== 0 || interrupted !== undefined) {
            return { lane: lane.name, ok: false };
          }
        }
        return { lane: lane.name, ok: true };
      }),
    );
    return interrupted !== undefined || !results.every((lane) => lane.ok)
      ? 1
      : 0;
  } finally {
    if (graceTimer !== undefined) clearTimeout(graceTimer);
    for (const [signal, handler] of signalHandlers) {
      signalSource.removeListener(signal, handler);
    }
  }
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [justExecutable, base, ...rest] = process.argv.slice(2);
  if (
    typeof justExecutable !== "string" ||
    justExecutable === "" ||
    typeof base !== "string" ||
    base === "" ||
    rest.length > 0
  ) {
    process.stderr.write(
      "사용법: node harness/ci/gate-macos-tail.mjs <just-executable> <base>\n",
    );
    process.exitCode = 2;
  } else {
    process.exitCode = await runMacosTail(
      repoRoot,
      justExecutable,
      base,
      spawnBuffered,
      MACOS_TAIL_LANES,
      { handleSignals: true },
    );
  }
}
