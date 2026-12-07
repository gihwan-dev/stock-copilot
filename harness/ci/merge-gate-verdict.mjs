import { appendFileSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { GATE_APPROVAL_SKIPPED_JOBS, GATE_SCOPE_JOB } from "./split-jobs.mjs";

export const AGGREGATES = [
  {
    file: "merge-gate.yml",
    job: "merge-gate",
    scopeJob: GATE_SCOPE_JOB,
    approvalSkippedJobs: GATE_APPROVAL_SKIPPED_JOBS,
  },
  { file: "ci.yml", job: "linux" },
];

const isObject = (value) =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const isEmptyOutputs = (outputs) =>
  outputs === undefined ||
  (isObject(outputs) && Object.keys(outputs).length === 0);

export const expectedParts = (workflow, job) => {
  const needs = workflow?.jobs?.[job]?.needs;
  return Array.isArray(needs) ? [...needs].sort() : [];
};

export const partProblems = (needs, expected, scopePolicy = undefined) => {
  if (!isObject(needs) || expected.length === 0)
    return ["나눈 작업 결과를 읽지 못했다"];
  const names = Object.keys(needs).sort();
  const missing = isDeepStrictEqual(names, expected)
    ? []
    : [
        `나눈 작업 목록이 워크플로와 다르다(받은 것 ${names.join(", ") || "없음"}, 기대 ${expected.join(", ")})`,
      ];
  const scopeJob = scopePolicy?.scopeJob;
  const skippedAllowlist = Array.isArray(scopePolicy?.approvalSkippedJobs)
    ? scopePolicy.approvalSkippedJobs
    : [];
  const scopePart =
    typeof scopeJob === "string" && expected.includes(scopeJob)
      ? needs[scopeJob]
      : undefined;
  const approvalOnlyScope =
    scopePart?.result === "success" &&
    scopePart?.outputs?.checked === "yes" &&
    scopePart?.outputs?.heavy === "no";
  const isApprovedSkip = (job) => {
    if (
      !approvalOnlyScope ||
      job === scopeJob ||
      !skippedAllowlist.includes(job)
    ) {
      return false;
    }
    const part = needs[job];
    return part?.result === "skipped" && isEmptyOutputs(part?.outputs);
  };
  const problems = expected.flatMap((job) => {
    if (isApprovedSkip(job)) return [];
    const part = needs[job];
    return [
      ...(part?.result === "success"
        ? []
        : [`${job}: 결과가 success가 아니다(${part?.result ?? "없음"})`]),
      ...(part?.outputs?.checked === "yes"
        ? []
        : [`${job}: 마지막 단계의 완료 출력이 없다`]),
    ];
  });
  const scopes = new Set(
    expected
      .filter((job) => !isApprovedSkip(job))
      .map((job) => needs[job]?.outputs?.heavy ?? ""),
  );
  return [
    ...missing,
    ...problems,
    ...(scopes.size === 1 && ["", "no"].includes([...scopes][0])
      ? []
      : ["나눈 작업의 검사 범위 판정이 서로 다르다"]),
  ];
};

const parseNeeds = (text) => {
  try {
    return JSON.parse(text ?? "");
  } catch {
    return undefined;
  }
};

const repoRoot = resolve(fileURLToPath(import.meta.url), "..", "..", "..");

const readWorkflow = (root, file) => {
  try {
    return JSON.parse(
      readFileSync(join(root, ".github", "workflows", file), "utf8"),
    );
  } catch {
    return undefined;
  }
};

export const verdict = (root, file, job, environment) => {
  const aggregate = AGGREGATES.find(
    (entry) => entry.file === file && entry.job === job,
  );
  const parts = expectedParts(readWorkflow(root, file), job);
  const problems =
    aggregate !== undefined
      ? partProblems(parseNeeds(environment.NEEDS), parts, aggregate)
      : [`${file}#${job}: 집계 작업이 아니다`];
  return { problems, parts };
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [mode, file, job, ...rest] = process.argv.slice(2);
  if (mode === "checked" && file === undefined) {
    if (process.env.GITHUB_OUTPUT === undefined) {
      process.stderr.write("GITHUB_OUTPUT이 없다\n");
      process.exitCode = 1;
    } else {
      appendFileSync(process.env.GITHUB_OUTPUT, "checked=yes\n");
    }
  } else if (
    mode === "verdict" &&
    file !== undefined &&
    job !== undefined &&
    rest.length === 0
  ) {
    const { problems, parts } = verdict(repoRoot, file, job, process.env);
    problems.forEach((problem) => process.stderr.write(`${job}: ${problem}\n`));
    process.stdout.write(
      `${job}: ${parts.join(", ") || "나눈 작업 없음"} ${problems.length === 0 ? "모두 성공" : `문제 ${problems.length}건`}\n`,
    );
    process.exitCode = problems.length === 0 ? 0 : 1;
  } else {
    process.stderr.write(
      "사용법: merge-gate-verdict.mjs checked | merge-gate-verdict.mjs verdict <워크플로 파일> <집계 작업>\n",
    );
    process.exitCode = 1;
  }
}
