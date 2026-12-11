import { strict as assert } from "node:assert";
import { createRequire } from "node:module";
import { join } from "node:path";
import { test } from "node:test";
import {
  allowlistLinter,
  appAllowlists,
  lintCases,
  localRuleMessages,
  readCases,
} from "../../../harness/eslint-violations/lint.mjs";
import { caseProblems } from "../../../harness/eslint-violations/verdict.mjs";
import { desktopRoot } from "./paths.mjs";

const { cases } = readCases();
const allFiles = Object.keys(cases);

const expectedLists = {
  PLATFORM_FILE_ALLOWLIST: [
    "src/shared/platform/index.ts",
    "src/shared/platform/input.ts",
    "src/shared/platform/canvasTheme.ts",
    "src/shared/platform/detach.ts",
    "src/shared/platform/quote.ts",
    "src/shared/platform/refetch-pace.ts",
    "src/shared/platform/signal-guide.ts",
    "src/shared/platform/tab-room.ts",
    "src/shared/platform/useCoreEvent.ts",
    "src/shared/platform/useDocumentTitle.ts",
  ],
  IPC_TESTING_FILE_ALLOWLIST: [
    "src/shared/ipc/testing/fakes.ts",
    "src/shared/ipc/testing/mockBindings.ts",
    "src/shared/ipc/testing/responses.ts",
  ],
  TYPE_PREDICATE_ALLOWLIST: ["src/shared/lib/money.ts"],
  THROW_ALLOWLIST: ["src/shared/ipc/testing/fakes.ts"],
  CHART_NUMBER_ALLOWLIST: [
    "src/shared/ds/LineChart.tsx",
    "src/shared/ds/DonutChart.tsx",
    "src/shared/ds/Treemap.tsx",
    "src/shared/ds/CandleChart.tsx",
  ],
  RAW_TYPE_ALLOWLIST: [
    "src/shared/ds/testing/overflow.ts",
    "src/shared/ds/testing/overflow-geometry.ts",
    "src/shared/ds/testing/stress.ts",
    "src/shared/ds/Markdown.tsx",
    "src/shared/platform/input.ts",
    "src/shared/platform/canvasTheme.ts",
    "src/shared/lib/brand.ts",
    "src/shared/lib/money.ts",
    "src/shared/lib/format.ts",
    "src/shared/ipc/schema.ts",
    "src/shared/ipc/event-schema.ts",
    "src/shared/ipc/settings-schema.ts",
    "src/shared/ipc/bindings.ts",
  ],
  PROMISE_REJECTION_ALLOWLIST: [
    "src/shared/platform/input.ts",
    "src/shared/ipc/call.ts",
    "src/shared/platform/detach.ts",
  ],
  MONEY_FILE: "src/shared/lib/money.ts",
  MONEY_KEY_READERS: [],
  MESSAGES_FILES: ["src/**/messages.ts"],
  FILE_PLACEHOLDERS: [".gitkeep"],
};

const withList = (name, value) => ({ ...appAllowlists, [name]: value });

const failingWith = async (lists, files = allFiles) => {
  const linted = await lintCases(files, undefined, allowlistLinter(lists));
  return files.filter(
    (file) =>
      caseProblems(cases[file].expect, linted.get(file)?.keys ?? []).length > 0,
  );
};

const nearbyCases = (entry) => {
  const name = entry.slice(entry.lastIndexOf("/") + 1);
  const folder = entry.includes("*")
    ? undefined
    : entry.slice(0, entry.lastIndexOf("/") + 1);
  return allFiles.filter(
    (file) =>
      file === entry ||
      file.endsWith(`/${name}`) ||
      (folder !== undefined && folder !== "" && file.startsWith(folder)) ||
      JSON.stringify(cases[file].expect).includes(name),
  );
};

const someCaseFails = async (lists, entry) => {
  const nearby = nearbyCases(entry);
  if (nearby.length > 0 && (await failingWith(lists, nearby)).length > 0)
    return "fails";
  return (await failingWith(lists)).length > 0 ? "fails" : "survives";
};

test("the file allowlists of harness 4.2 hold exactly the documented entries", () => {
  assert.deepEqual({ ...appAllowlists }, expectedLists);
});

test("the unchanged allowlists pass every case through the allowlist builder", async () => {
  assert.deepEqual(await failingWith({ ...appAllowlists }), []);
});

test("removing any single allowlist entry makes some case fail", async () => {
  const variants = Object.entries(expectedLists)
    .filter(([, value]) => Array.isArray(value))
    .flatMap(([name, entries]) =>
      entries.map((entry) => ({
        entry,
        label: `${name} - ${entry}`,
        lists: withList(
          name,
          entries.filter((other) => other !== entry),
        ),
      })),
    );
  const survivors = [];
  for (const { entry, label, lists } of variants) {
    if ((await someCaseFails(lists, entry)) === "survives")
      survivors.push(label);
  }
  assert.deepEqual(survivors, []);
});

test("adding a file to any allowlist makes some case fail", async () => {
  const additions = [
    ["PLATFORM_FILE_ALLOWLIST", "src/shared/platform/unlisted.ts"],
    ["TYPE_PREDICATE_ALLOWLIST", "src/shared/lib/unlisted-predicate.ts"],
    ["THROW_ALLOWLIST", "src/app/failure/throw.ts"],
    ["CHART_NUMBER_ALLOWLIST", "src/shared/ds/numbers/number-call.ts"],
    ["RAW_TYPE_ALLOWLIST", "src/features/raw/string-param.ts"],
    ["PROMISE_REJECTION_ALLOWLIST", "src/features/promise/catch.ts"],
    ["MONEY_KEY_READERS", "src/features/money/computed.ts"],
    ["MESSAGES_FILES", "src/app/text/hangul.ts"],
  ];
  const survivors = [];
  for (const [name, file] of additions) {
    const lists = withList(name, [...appAllowlists[name], file]);
    if ((await someCaseFails(lists, file)) === "survives")
      survivors.push(`${name} + ${file}`);
  }
  assert.deepEqual(survivors, []);
});

test("moving the money file makes the money cases fail", async () => {
  const failing = await failingWith(
    withList("MONEY_FILE", "src/shared/lib/format.ts"),
  );
  assert.ok(failing.includes("src/features/money/compare.ts"));
});

test("turning off any local rule makes exactly its cases fail", async () => {
  const survivors = [];
  for (const rule of Object.keys(localRuleMessages)) {
    const files = allFiles.filter(
      (file) =>
        Array.isArray(cases[file].expect) &&
        cases[file].expect.some((key) => key.startsWith(`${rule} :: `)),
    );
    assert.notDeepEqual(files, [], rule);
    const linted = await lintCases(files, {
      files,
      rules: { [rule]: "off" },
    });
    files
      .filter(
        (file) =>
          caseProblems(cases[file].expect, linted.get(file)?.keys ?? [])
            .length === 0,
      )
      .forEach((file) => survivors.push(`${rule} ${file}`));
  }
  assert.deepEqual(survivors, []);
});

test("every message of every local rule is expected by some case", () => {
  const expected = new Set(
    Object.values(cases).flatMap((spec) =>
      Array.isArray(spec.expect) ? spec.expect : [],
    ),
  );
  const missing = Object.entries(localRuleMessages).flatMap(
    ([rule, messages]) =>
      messages
        .map((message) => `${rule} :: ${message}`)
        .filter((key) => !expected.has(key)),
  );
  assert.deepEqual(missing, []);
});

test("local rules carry the documented severity and mode for each kind of file", async () => {
  const { ESLint } = createRequire(join(desktopRoot, "package.json"))("eslint");
  const app = new ESLint({ cwd: desktopRoot, cache: false });
  const rulesOf = async (file) =>
    (await app.calculateConfigForFile(join(desktopRoot, file))).rules;
  const table = [
    [
      "src/features/home/ui/HomeScreen.tsx",
      "local/no-ui-text",
      [2, { screen: "on" }],
    ],
    ["src/app/main.tsx", "local/no-ui-text", [2, { screen: "on" }]],
    ["src/shared/ds/Button.tsx", "local/no-ui-text", [2, { screen: "on" }]],
    ["src/shared/lib/result.ts", "local/no-ui-text", [2, { screen: "off" }]],
    ["src/shared/lib/messages.ts", "local/no-ui-text", [0]],
    [
      "src/features/home/messages.ts",
      "local/no-brand-creation",
      [2, { mode: "messages" }],
    ],
    [
      "src/shared/lib/brand.ts",
      "local/no-brand-creation",
      [2, { mode: "brand-file" }],
    ],
    [
      "src/shared/lib/result.ts",
      "local/no-brand-creation",
      [2, { mode: "forbid" }],
    ],
    ["src/shared/lib/brand.ts", "local/no-raw-types", [0]],
    ["src/shared/lib/result.ts", "local/no-raw-types", [2]],
    ["src/shared/ipc/call.ts", "local/no-promise-catch", [0]],
    ["src/shared/ipc/client.ts", "local/no-promise-catch", [2]],
    ["src/shared/lib/result.ts", "local/no-comments", [2]],
    [
      "src/features/home/ui/HomeScreen.tsx",
      "local/no-money-coercion",
      [
        2,
        {
          moneyFile: "src/shared/lib/money.ts",
          keyReaders: [],
        },
      ],
    ],
  ];
  const wrong = [];
  for (const [file, rule, want] of table) {
    const entry = (await rulesOf(file))[rule] ?? [0];
    const full = Array.isArray(entry) ? entry : [entry];
    const got = want.length === 1 ? full.slice(0, 1) : full;
    if (JSON.stringify(got) !== JSON.stringify(want))
      wrong.push(`${file} ${rule} ${JSON.stringify(got)}`);
  }
  assert.deepEqual(wrong, []);
});

test("files outside .ts and .tsx under src get the extension check and no inline config", async () => {
  const { ESLint } = createRequire(join(desktopRoot, "package.json"))("eslint");
  const app = new ESLint({ cwd: desktopRoot, cache: false });
  for (const file of [
    "src/features/x.TSX",
    "src/features/x.JS",
    "src/shared/ds/tokens.css",
    "src/features/README",
  ]) {
    const path = join(desktopRoot, file);
    assert.equal(await app.isPathIgnored(path), false, file);
    const config = await app.calculateConfigForFile(path);
    assert.deepEqual(
      config.rules["local/forbidden-file"][1].checkExtension,
      true,
      file,
    );
    assert.equal(config.linterOptions.noInlineConfig, true, file);
  }
});

test("a node_modules folder inside src is still linted", async () => {
  const { ESLint } = createRequire(join(desktopRoot, "package.json"))("eslint");
  const app = new ESLint({ cwd: desktopRoot, cache: false });
  for (const file of [
    "src/features/node_modules/evil.ts",
    "src/shared/platform/node_modules/x/index.ts",
  ])
    assert.equal(await app.isPathIgnored(join(desktopRoot, file)), false, file);
});

test("every rule changed by a file exception block is undisableable", async () => {
  const { appConfig } = await import("../eslint/app-config.mjs");
  const config = appConfig({
    ...appAllowlists,
    THROW_ALLOWLIST: ["src/shared/lib/x.ts"],
    CHART_NUMBER_ALLOWLIST: ["src/shared/ds/Chart.tsx"],
  });
  const tsFiles = JSON.stringify(["src/**/*.ts", "src/**/*.tsx"]);
  const main = config.find(
    (block) =>
      JSON.stringify(block.files) === tsFiles &&
      block.rules?.["local/no-comments"] !== undefined,
  );
  const undisableable =
    main.rules["@eslint-community/eslint-comments/no-restricted-disable"].slice(
      1,
    );
  const exceptionRules = [
    ...new Set(
      config
        .filter(
          (block) =>
            block.name === undefined &&
            block.rules !== undefined &&
            block.files !== undefined &&
            JSON.stringify(block.files) !== tsFiles,
        )
        .flatMap((block) => Object.keys(block.rules)),
    ),
  ];
  assert.ok(exceptionRules.length > 10);
  assert.deepEqual(
    exceptionRules.filter(
      (rule) =>
        !undisableable.includes(rule) &&
        !undisableable.some(
          (entry) =>
            entry.endsWith("/*") && rule.startsWith(entry.slice(0, -1)),
        ),
    ),
    [],
  );
});
