import { strict as assert } from "node:assert";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { installActionSpec, readTools } from "../tools.mjs";
import { readPolicy, workflowFindings } from "../workflow-policy/check.mjs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");

const policy = readPolicy(repoRoot);
const tools = installActionSpec(readTools(repoRoot));
const read = (name) =>
  JSON.parse(readFileSync(join(repoRoot, ".github/workflows", name), "utf8"));
const check = (path, data) =>
  workflowFindings(
    path,
    `${JSON.stringify(data, undefined, 2)}\n`,
    policy,
    tools,
  );
const ciPath = ".github/workflows/ci.yml";
const nightlyPath = ".github/workflows/nightly.yml";

const ciConcurrency = {
  group: "${{ github.workflow }}-${{ github.ref }}",
  "cancel-in-progress": true,
};
const mutationSlotConcurrency = {
  group:
    "macos-mutants-slot-${{ (contains(matrix.shard, '0/') || contains(matrix.shard, '2/') || contains(matrix.shard, '4/') || contains(matrix.shard, '6/') || contains(matrix.shard, '8/')) && '0' || '1' }}",
  queue: "max",
  "cancel-in-progress": false,
};

const shardSlot = (shard) =>
  ["0/", "2/", "4/", "6/", "8/"].some((part) => shard.includes(part))
    ? "0"
    : "1";

test("일간과 주간 변이 matrix는 각각 1 또는 2개의 러너로 제한한다", () => {
  const workflow = read("nightly.yml");
  for (const name of ["mutants", "mutants-daily"]) {
    assert.equal(workflow.jobs[name].strategy["max-parallel"], 2, name);
    for (const value of [0, 1.5, 3, "2", null]) {
      const changed = structuredClone(workflow);
      changed.jobs[name].strategy["max-parallel"] = value;
      assert.ok(
        check(nightlyPath, changed).includes(`strategy:${name}`),
        `${name} ${value}`,
      );
    }
    const missing = structuredClone(workflow);
    delete missing.jobs[name].strategy["max-parallel"];
    assert.ok(
      check(nightlyPath, missing).includes(`strategy:${name}`),
      `${name} missing`,
    );
    const single = structuredClone(workflow);
    single.jobs[name].strategy["max-parallel"] = 1;
    assert.ok(
      !check(nightlyPath, single).includes(`strategy:${name}`),
      `${name} one`,
    );
  }
});

test("CI는 같은 브랜치의 구형 실행을 취소해 러너 적체를 막고 master macOS는 단일 슬롯으로 직렬화하며 서명 워크플로는 취소하지 않는다", () => {
  const workflow = read("ci.yml");
  const gate = read("merge-gate.yml");
  const signatures = read("signatures.yml");
  const singleSlot = {
    group: "macos-mutants-slot-0",
    queue: "max",
    "cancel-in-progress": false,
  };
  assert.deepEqual(workflow.concurrency, ciConcurrency);
  assert.equal(workflow.concurrency["cancel-in-progress"], true);
  assert.equal(
    workflow.concurrency.group,
    "${{ github.workflow }}-${{ github.ref }}",
  );
  assert.equal(signatures.concurrency, undefined);
  assert.deepEqual(workflow.jobs.macos.concurrency, singleSlot);
  assert.deepEqual(workflow.jobs["diff-mutants-macos"].concurrency, singleSlot);
  const gateMacosJobs = Object.entries(gate.jobs)
    .filter(([, job]) => job["runs-on"] === "macos-15")
    .map(([name]) => name);
  assert.deepEqual(gateMacosJobs, [
    "merge-gate-macos",
    "merge-gate-macos-check",
  ]);
  assert.ok(1 + gateMacosJobs.length <= 5);
  assert.deepEqual(check(ciPath, workflow), []);
  for (const changedMacos of [
    undefined,
    { group: "macos-mutants-slot-0", queue: "max", "cancel-in-progress": true },
    { group: "other", queue: "max", "cancel-in-progress": false },
  ]) {
    const changed = structuredClone(workflow);
    if (changedMacos === undefined) delete changed.jobs.macos.concurrency;
    else changed.jobs.macos.concurrency = changedMacos;
    assert.notDeepEqual(
      check(ciPath, changed),
      [],
      JSON.stringify(changedMacos),
    );
  }
  for (const changedConcurrency of [
    {
      group:
        "${{ github.workflow }}-${{ github.ref }}-${{ github.ref == 'refs/heads/master' && format('{0}-{1}', github.run_id, github.run_attempt) || 'branch' }}",
      "cancel-in-progress": "${{ github.ref != 'refs/heads/master' }}",
    },
    {
      ...ciConcurrency,
      group: "${{ github.workflow }}-${{ github.ref }}-${{ github.run_id }}",
    },
    { ...ciConcurrency, "cancel-in-progress": false },
    undefined,
  ]) {
    const changed = structuredClone(workflow);
    if (changedConcurrency === undefined) delete changed.concurrency;
    else changed.concurrency = changedConcurrency;
    assert.notDeepEqual(
      check(ciPath, changed),
      [],
      JSON.stringify(changedConcurrency),
    );
  }
});

test("야간 변이 작업만 2슬롯 대기열을 공유하고 일간 macOS·Linux 검사는 막지 않는다", () => {
  const workflow = read("nightly.yml");
  assert.equal(workflow.concurrency, undefined);
  assert.equal(workflow.jobs.changes.concurrency, undefined);
  assert.equal(workflow.jobs.macos.concurrency, undefined);
  assert.equal(workflow.jobs.linux.concurrency, undefined);
  assert.deepEqual(workflow.jobs.mutants.concurrency, mutationSlotConcurrency);
  assert.deepEqual(
    workflow.jobs["mutants-daily"].concurrency,
    mutationSlotConcurrency,
  );
  assert.equal(
    workflow.jobs.mutants.if,
    "github.event.schedule == '0 14 * * 0' || (github.event_name == 'workflow_dispatch' && inputs.mode == 'full')",
  );
  assert.equal(
    workflow.jobs["mutants-daily"].if,
    "github.event.schedule == '0 18 * * *' || (github.event_name == 'workflow_dispatch' && inputs.mode == 'daily')",
  );
  assert.deepEqual(check(nightlyPath, workflow), []);
  const weeklySlots = { 0: 0, 1: 0 };
  for (const shard of workflow.jobs.mutants.strategy.matrix.shard) {
    const slot = shardSlot(shard);
    const index = Number(shard.split("/")[0]);
    assert.equal(slot, String(index % 2), shard);
    weeklySlots[slot] += 1;
  }
  assert.deepEqual(weeklySlots, { 0: 64, 1: 64 });
  for (let total = 1; total <= 8; total += 1) {
    const slots = new Set();
    for (let index = 0; index < total; index += 1) {
      const shard = `${index}/${total}`;
      const slot = shardSlot(shard);
      assert.equal(slot, String(index % 2), shard);
      slots.add(slot);
    }
    assert.ok(slots.size <= 2);
  }
  const withTopConcurrency = structuredClone(workflow);
  withTopConcurrency.concurrency = {
    group: "${{ github.workflow }}-runner-capacity",
    queue: "max",
    "cancel-in-progress": false,
  };
  assert.ok(
    check(nightlyPath, withTopConcurrency).includes(
      "unknown-key:top.concurrency",
    ),
  );
  const withMacosConcurrency = structuredClone(workflow);
  withMacosConcurrency.jobs.macos.concurrency = mutationSlotConcurrency;
  assert.ok(
    check(nightlyPath, withMacosConcurrency).includes(
      "unknown-key:jobs.macos.concurrency",
    ),
  );
  for (const jobName of ["mutants", "mutants-daily"]) {
    for (const changedConcurrency of [
      { ...mutationSlotConcurrency, queue: "single" },
      { ...mutationSlotConcurrency, "cancel-in-progress": true },
      { ...mutationSlotConcurrency, group: "${{ github.workflow }}-mutants" },
      undefined,
    ]) {
      const changed = structuredClone(workflow);
      if (changedConcurrency === undefined)
        delete changed.jobs[jobName].concurrency;
      else changed.jobs[jobName].concurrency = changedConcurrency;
      assert.notDeepEqual(
        check(nightlyPath, changed),
        [],
        `${jobName} ${JSON.stringify(changedConcurrency)}`,
      );
    }
  }
});
