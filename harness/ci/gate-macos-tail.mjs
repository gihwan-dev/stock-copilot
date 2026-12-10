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

const spawnBuffered = (command, args, cwd) =>
  new Promise((resolveRun) => {
    const started = Date.now();
    const child = spawn(command, args, {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const stdoutChunks = [];
    const stderrChunks = [];
    child.stdout?.on("data", (chunk) => stdoutChunks.push(chunk));
    child.stderr?.on("data", (chunk) => stderrChunks.push(chunk));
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
) => {
  const results = await Promise.all(
    lanes.map(async (lane) => {
      const steps = [];
      for (const step of lane.steps) {
        const [command, args] = step.build(justExecutable, base);
        const outcome = await runner(command, args, root);
        steps.push({ name: step.name, ...outcome });
        if (outcome.status !== 0) {
          return { lane: lane.name, ok: false, steps };
        }
      }
      return { lane: lane.name, ok: true, steps };
    }),
  );
  for (const lane of results) {
    for (const step of lane.steps) {
      const seconds = (step.durationMs / 1000).toFixed(1);
      process.stdout.write(
        `[gate-macos-tail:${lane.lane}/${step.name}] status=${step.status} (${seconds}s)\n`,
      );
      if (step.stdout !== "") process.stdout.write(step.stdout);
      if (step.stderr !== "") process.stderr.write(step.stderr);
    }
  }
  return results.every((lane) => lane.ok) ? 0 : 1;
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
    process.exitCode = await runMacosTail(repoRoot, justExecutable, base);
  }
}
