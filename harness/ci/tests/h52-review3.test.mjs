import { strict as assert } from "node:assert";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { failureCode, remoteCheckFrom } from "../remote-check.mjs";
import { recordProblems } from "../review-records/check.mjs";
import {
  GATE_NEEDS,
  GATE_PARTS,
  LINUX_PARTS,
  PART_STEPS,
} from "../split-jobs.mjs";
import { repoRoot } from "./signature-repo.mjs";

const sha = "a".repeat(40);
const run = {
  id: 31,
  run_attempt: 2,
  head_sha: sha,
  event: "push",
  head_branch: "merge/x",
  status: "completed",
  conclusion: "success",
  path: ".github/workflows/merge-gate.yml",
  repository: { full_name: "gihwan-dev/stock-copilot" },
  head_repository: { full_name: "gihwan-dev/stock-copilot" },
};
const job = (name, steps) => ({
  name,
  head_sha: sha,
  run_attempt: 2,
  status: "completed",
  conclusion: "success",
  steps: steps.map((step) => ({
    name: step,
    status: "completed",
    conclusion: "success",
  })),
});
const gate = {
  file: "merge-gate.yml",
  jobs: [...GATE_NEEDS, "merge-gate"],
};
const gateJobs = [...GATE_NEEDS, "merge-gate"].map((name) =>
  job(
    name,
    name === GATE_PARTS[0]
      ? PART_STEPS[name].filter((step) => step !== "branch checkout")
      : PART_STEPS[name],
  ),
);
const staticJobIndex = GATE_NEEDS.indexOf(GATE_PARTS[0]);
const ciRun = { ...run, id: 30, path: ".github/workflows/ci.yml" };
const signatureRun = {
  ...run,
  id: 29,
  path: ".github/workflows/signatures.yml",
};
const ciJobs = [
  ...[...LINUX_PARTS, "linux"].map((name) => job(name, PART_STEPS[name])),
  job("diff-mutants-plan", ["range", "diff mutants plan"]),
  job("diff-mutants-verdict", ["diff mutants aggregate"]),
];
const signatureJobs = [
  job("signatures", ["signatures from the base checkout"]),
];

test("성공 작업의 필수 단계 누락을 단계 이름과 함께 거부한다", async () => {
  const jobs = gateJobs;
  assert.equal(failureCode(sha, run, jobs, gate), "MISSING_REQUIRED_STEPS");
  const read = async (path) => {
    if (path.includes("workflows/ci.yml/"))
      return { total_count: 1, workflow_runs: [ciRun] };
    if (path.includes("workflows/signatures.yml/"))
      return { total_count: 1, workflow_runs: [signatureRun] };
    if (path.includes("workflows/merge-gate.yml/"))
      return { total_count: 1, workflow_runs: [run] };
    if (path.includes("runs/30/"))
      return { total_count: ciJobs.length, jobs: ciJobs };
    if (path.includes("runs/29/"))
      return { total_count: signatureJobs.length, jobs: signatureJobs };
    return { total_count: jobs.length, jobs };
  };
  await assert.rejects(
    remoteCheckFrom(sha, read),
    (error) =>
      error.code === "MISSING_REQUIRED_STEPS" &&
      /merge-gate-static.*branch checkout/u.test(error.message),
  );
  assert.equal(
    failureCode(sha, { ...run, head_sha: "b".repeat(40) }, jobs, gate),
    "INVALID_EVIDENCE",
  );
  assert.equal(
    failureCode(
      sha,
      { ...run, conclusion: "failure" },
      gateJobs.map((entry, index) =>
        index === staticJobIndex ? { ...entry, conclusion: "failure" } : entry,
      ),
      gate,
    ),
    "CHECK_FAILED",
  );
});

const git = (ref) => {
  const result = spawnSync("git", ["rev-parse", ref], {
    cwd: repoRoot,
    encoding: "utf8",
  });
  assert.equal(result.status, 0);
  return result.stdout.trim();
};

test("리뷰 생략에는 실제 회차 0을 적고 리뷰 절을 함께 두지 않는다", () => {
  const before = git("HEAD^");
  const after = git("HEAD");
  const waiver = `# 리뷰 기록 X-999

## 커밋

| 회차 | 기준 SHA | 대상 SHA |
|---|---|---|
| 1 | ${before} | ${after} |

## 리뷰 생략

- 결정: 사용자
- 사유: 문서 내용의 단순 수정이라 독립 리뷰를 생략하기로 했다.

## 측정

| 항목 | 값 |
|---|---|
| 리뷰 등급 | 1 |
| 리뷰 회차 | 0 |
`;
  assert.deepEqual(recordProblems(repoRoot, waiver, "X-999"), []);
  assert.notDeepEqual(
    recordProblems(
      repoRoot,
      waiver.replace("| 리뷰 회차 | 0 |", "| 리뷰 회차 | 1 |"),
      "X-999",
    ),
    [],
  );
  const review =
    "## 리뷰 (회차 99)\n\n| 번호 | 등급 |\n|---|---|\n| 1 | 없음 |\n\n";
  assert.notDeepEqual(
    recordProblems(
      repoRoot,
      waiver.replace("## 리뷰 생략", `${review}## 리뷰 생략`),
      "X-999",
    ),
    [],
  );
  assert.notDeepEqual(
    recordProblems(
      repoRoot,
      waiver.replace("- 결정: 사용자", "- 결정: 구현자"),
      "X-999",
    ),
    [],
  );
});
