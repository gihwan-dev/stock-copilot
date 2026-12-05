import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { mkdtempSync } from "../../../harness/ci/test-temp.mjs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { dumpJustfile } from "../../../harness/check-list/list.mjs";
import { repoRoot } from "./paths.mjs";

const LANES = [
  "check-app-tests",
  "check-harness-tests",
  "check-rust",
  "coverage-check",
];

const justfileText = readFileSync(join(repoRoot, "justfile"), "utf8");

const laneBody = (lane, failing) =>
  [
    `    touch "$LANES_DIR/${lane}.start"`,
    `    for _ in $(seq 200); do [ "$(ls "$LANES_DIR" | grep -c '[.]start$')" -eq ${LANES.length} ] && break; sleep 0.05; done`,
    `    [ "$(ls "$LANES_DIR" | grep -c '[.]start$')" -eq ${LANES.length} ]`,
    `    touch "$LANES_DIR/${lane}.done"`,
    ...(lane === failing ? ["    exit 3"] : []),
  ].join("\n");

const withLaneBodies = (failing) =>
  LANES.reduce((text, lane) => {
    const pattern = new RegExp(
      `^(${lane}:[^\\n]*\\n)(?: {4}[^\\n]*\\n)+`,
      "mu",
    );
    assert.match(text, pattern, lane);
    return text.replace(
      pattern,
      (_, header) => `${header}${laneBody(lane, failing)}\n`,
    );
  }, justfileText);

const runLanes = (failing) => {
  const directory = mkdtempSync(join(tmpdir(), "check-lanes-"));
  const lanes = join(directory, "lanes");
  try {
    mkdirSync(lanes);
    writeFileSync(join(directory, "justfile"), withLaneBodies(failing));
    const run = spawnSync(
      "just",
      [
        "--justfile",
        join(directory, "justfile"),
        "--working-directory",
        repoRoot,
        "check-lanes",
      ],
      {
        encoding: "utf8",
        env: { ...process.env, LANES_DIR: lanes },
        timeout: 60_000,
      },
    );
    return {
      status: run.status,
      done: LANES.filter((lane) => existsSync(join(lanes, `${lane}.done`))),
    };
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
};

test("just check runs its four lanes at once and a failing lane fails the check after every lane finishes", () => {
  const recipes = dumpJustfile(join(repoRoot, "justfile")).recipes;
  for (const [group, members] of [
    ["check-lanes", ["check-node-tests", "check-rust", "coverage-check"]],
    ["check-node-tests", ["check-app-tests", "check-harness-tests"]],
  ]) {
    assert.deepEqual(recipes[group].attributes, ["parallel"], group);
    assert.deepEqual(
      recipes[group].dependencies.map((dependency) => dependency.recipe),
      members,
    );
    assert.deepEqual(recipes[group].body, [], group);
  }
  assert.deepEqual(runLanes(undefined), { status: 0, done: LANES });
  for (const failing of LANES) {
    const result = runLanes(failing);
    assert.notEqual(result.status, 0, failing);
    assert.deepEqual(result.done, LANES, failing);
  }
});
