import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { repoRoot } from "./fixture.mjs";

const SKILL_FILE = ".claude/skills/stock-collect/SKILL.md";

const SECRETS =
  "secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN --";

const BINARY = "./target/release/stock-collect";

const DEFAULT_RUN = `${SECRETS} ${BINARY} sync --target test`;

const RUNS = [
  DEFAULT_RUN,
  `${SECRETS} ${BINARY} sync --target test --app-stopped`,
  `${SECRETS} ${BINARY} sync --target data`,
  `${SECRETS} ${BINARY} sync --target data --app-stopped`,
];

const REPORT = `${BINARY} report`;

const EXPECTED_ALLOWED = [...RUNS, REPORT].map((command) => `Bash(${command})`);

const EXPECTED_DISALLOWED = ["Edit", "Write", "NotebookEdit"];

const FORBIDDEN = [
  "*",
  "secret get",
  "secret header",
  "secret list",
  "secret set",
  "printenv",
  " env",
  "sh -c",
  "bash -c",
  "python",
  "node ",
  "security ",
  "curl",
  "cargo",
  "notion-load",
  "notion-init",
  "check-env",
  " toss ",
  " feeds ",
  "--config",
  "--report",
  "--toss-dir",
  "--feeds-dir",
  "&",
  "|",
  ";",
  ">",
  "<",
  "$",
  "`",
  "\n",
];

const readSkill = () => readFileSync(join(repoRoot, SKILL_FILE), "utf8");

const frontmatter = (text) => {
  const lines = text.split("\n");
  assert.equal(lines[0], "---");
  const end = lines.indexOf("---", 1);
  assert.ok(end > 0, "frontmatter end");
  return { head: lines.slice(1, end), body: lines.slice(end + 1) };
};

const listField = (head, name) => {
  const start = head.indexOf(`${name}:`);
  assert.ok(start >= 0, `${name} missing`);
  const items = [];
  for (const line of head.slice(start + 1)) {
    if (!line.startsWith("  - ")) {
      break;
    }
    items.push(line.slice("  - ".length));
  }
  return items;
};

const scalarField = (head, name) => {
  const line = head.find((entry) => entry.startsWith(`${name}: `));
  assert.ok(line, `${name} missing`);
  return line.slice(name.length + 2);
};

const ruleCommand = (rule) => {
  assert.ok(rule.startsWith("Bash(") && rule.endsWith(")"), rule);
  return rule.slice("Bash(".length, -1);
};

test("스킬 이름과 설명이 있다", () => {
  const { head } = frontmatter(readSkill());
  assert.equal(scalarField(head, "name"), "stock-collect");
  assert.ok(scalarField(head, "description").length > 0);
  const fields = head
    .filter((line) => /^[a-z-]+:/.test(line))
    .map((line) => line.split(":")[0]);
  assert.deepEqual(fields, [
    "name",
    "description",
    "allowed-tools",
    "disallowed-tools",
  ]);
});

test("allowed-tools가 정해진 다섯 명령과 정확히 같다", () => {
  const { head } = frontmatter(readSkill());
  assert.deepEqual(listField(head, "allowed-tools"), EXPECTED_ALLOWED);
});

test("disallowed-tools가 파일 쓰기 도구를 막는다", () => {
  const { head } = frontmatter(readSkill());
  assert.deepEqual(listField(head, "disallowed-tools"), EXPECTED_DISALLOWED);
});

const violations = (rule) => {
  const command = ruleCommand(rule);
  const found = FORBIDDEN.filter((needle) => command.includes(needle));
  const shaped = command.startsWith("secret ")
    ? RUNS.includes(command)
    : command === REPORT;
  return shaped ? found : [...found, "shape"];
};

test("허용 명령에 와일드카드·금지 명령·셸 연산자가 없다", () => {
  const { head } = frontmatter(readSkill());
  for (const rule of listField(head, "allowed-tools")) {
    assert.deepEqual(violations(rule), [], rule);
  }
});

test("금지 검사가 위반 예제를 잡는다", () => {
  for (const rule of [
    "Bash(secret get toss-client-id)",
    `Bash(${SECRETS} env)`,
    `Bash(${SECRETS} sh -c 'printenv')`,
    `Bash(${DEFAULT_RUN} *)`,
    `Bash(${SECRETS} ${BINARY} notion-load --target test --from /tmp)`,
    `Bash(${SECRETS} ${BINARY} toss --app-stopped)`,
    `Bash(${DEFAULT_RUN} && curl x)`,
    `Bash(${BINARY} report --report /tmp/x)`,
    `Bash(${BINARY} sync --target test)`,
  ]) {
    assert.notDeepEqual(violations(rule), [], rule);
  }
});

test("본문의 실행 줄은 고정 명령과 같다", () => {
  const { body } = frontmatter(readSkill());
  const fenced = [];
  let inside = false;
  for (const line of body) {
    if (line.startsWith("```")) {
      inside = !inside;
    } else if (inside) {
      fenced.push(line);
    }
  }
  assert.deepEqual(fenced, [DEFAULT_RUN, REPORT]);
  const secretLines = body.filter((line) => line.startsWith("secret "));
  assert.deepEqual(secretLines, [DEFAULT_RUN]);
});

test("금지 문장이 본문에 남아 있다", () => {
  const text = readSkill();
  for (const phrase of [
    "`--app-stopped`는 스스로 붙이지 않는다",
    "빌드하지 않는다",
    "`secret get`",
    "매매·주문을 하지 않는다",
    "노션 커넥터(MCP)로 노션에 직접 쓰거나 읽지 않는다",
    "JSONL·상태 파일 내용을 열어 보여 주지 않는다",
    "더하거나 빼거나 추정하지 않는다",
  ]) {
    assert.ok(text.includes(phrase), phrase);
  }
});
