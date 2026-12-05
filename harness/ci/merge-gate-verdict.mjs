import { appendFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const PARTS = [
  { job: "merge-gate-ts", prefix: "TS" },
  { job: "merge-gate-rust", prefix: "RUST" },
];

export const partProblems = (environment) => {
  const problems = PARTS.flatMap(({ job, prefix }) => [
    ...(environment[`${prefix}_RESULT`] === "success"
      ? []
      : [
          `${job}: 결과가 success가 아니다(${environment[`${prefix}_RESULT`] ?? "없음"})`,
        ]),
    ...(environment[`${prefix}_CHECKED`] === "yes"
      ? []
      : [`${job}: 마지막 단계의 완료 출력이 없다`]),
  ]);
  const scopes = new Set(
    PARTS.map(({ prefix }) => environment[`${prefix}_HEAVY`] ?? ""),
  );
  return [
    ...problems,
    ...(scopes.size === 1 && ["", "no"].includes([...scopes][0])
      ? []
      : ["나눈 작업의 검사 범위 판정이 서로 다르다"]),
  ];
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const mode = process.argv[2];
  if (mode === "checked") {
    if (process.env.GITHUB_OUTPUT === undefined) {
      process.stderr.write("GITHUB_OUTPUT이 없다\n");
      process.exitCode = 1;
    } else {
      appendFileSync(process.env.GITHUB_OUTPUT, "checked=yes\n");
    }
  } else if (mode === "verdict") {
    const problems = partProblems(process.env);
    problems.forEach((problem) =>
      process.stderr.write(`merge-gate: ${problem}\n`),
    );
    process.stdout.write(
      `merge-gate: ${PARTS.map(({ job }) => job).join(", ")} ${problems.length === 0 ? "모두 성공" : `문제 ${problems.length}건`}\n`,
    );
    process.exitCode = problems.length === 0 ? 0 : 1;
  } else {
    process.stderr.write("사용법: merge-gate-verdict.mjs checked|verdict\n");
    process.exitCode = 1;
  }
}
