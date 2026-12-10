import { spawn } from "node:child_process";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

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

const decodeChunks = (chunks) =>
  chunks.length === 0
    ? ""
    : chunks
        .map((chunk) =>
          typeof chunk === "string" ? chunk : chunk.toString("utf8"),
        )
        .join("");

const flushStep = (laneName, stepName, outcome, { stdout, stderr }) => {
  const seconds = (outcome.durationMs / 1000).toFixed(1);
  const header = `[gate-macos-tail:${laneName}/${stepName}] status=${outcome.status} (${seconds}s)\n`;
  stdout.write(`${header}${outcome.stdout}`);
  if (outcome.stderr !== "") stderr.write(outcome.stderr);
};

const flushInterruptedEntry = (entry, signal, { stdout, stderr }) => {
  if (entry.flushed) return;
  entry.flushed = true;
  const seconds = ((Date.now() - entry.started) / 1000).toFixed(1);
  const partialStdout = decodeChunks(entry.stdoutChunks);
  const partialStderr = decodeChunks(entry.stderrChunks);
  const header = `[gate-macos-tail:${entry.lane}/${entry.step}] interrupted=${signal} (${seconds}s)\n`;
  stdout.write(`${header}${partialStdout}`);
  if (partialStderr !== "") stderr.write(partialStderr);
};

const spawnBuffered = (command, args, cwd, tracker) =>
  new Promise((resolveRun) => {
    const started = Date.now();
    const child = spawn(command, args, {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    });
    tracker?.setCancel((signal) => {
      if (child.exitCode === null && child.signalCode === null) {
        child.kill(signal);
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
        stdout: Buffer.concat(stdoutChunks).toString("utf8"),
        stderr: `${Buffer.concat(stderrChunks).toString("utf8")}${error.message}\n`,
        durationMs: Date.now() - started,
      });
    });
    child.on("close", (code, signal) => {
      resolveRun({
        status: signal !== null ? 1 : (code ?? 1),
        stdout: Buffer.concat(stdoutChunks).toString("utf8"),
        stderr: Buffer.concat(stderrChunks).toString("utf8"),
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
  } = options;
  const io = { stdout, stderr };
  const active = new Set();
  let interrupted;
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
            flushed: false,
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
          if (!entry.flushed) {
            entry.flushed = true;
            flushStep(lane.name, step.name, outcome, io);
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
