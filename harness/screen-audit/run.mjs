import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { staticServer } from "../visual/server.mjs";
import { buildAudit } from "./build.mjs";
import { inspectWindowFill } from "./window-fill.mjs";

const root = resolve(import.meta.dirname, "../..");
const require = createRequire(join(root, "apps/desktop/package.json"));

export const sizes = Object.freeze({
  wide: { width: 1440, height: 900 },
  medium: { width: 1024, height: 700 },
  minimum: { width: 960, height: 640 },
  tall: { width: 1440, height: 2600 },
});
export const checkedSizes = Object.freeze(["wide", "medium", "minimum"]);
export const themes = Object.freeze(["light", "dark"]);

let launching = Promise.resolve();

const launchWithin = (chromium, folder, options) => {
  const turn = launching.then(async () => {
    const outer = process.env.TMPDIR;
    process.env.TMPDIR = folder;
    try {
      return await chromium.launch(options);
    } finally {
      if (outer === undefined) delete process.env.TMPDIR;
      else process.env.TMPDIR = outer;
    }
  });
  launching = turn.catch(() => undefined);
  return turn;
};

const browserFolders = new Set();

const discardBrowserFolders = () => {
  for (const folder of browserFolders)
    rmSync(folder, {
      recursive: true,
      force: true,
      maxRetries: 10,
      retryDelay: 100,
    });
};

export const launchBrowser = async () => {
  const { chromium } = require("@playwright/test");
  const folder = mkdtempSync(join(tmpdir(), "sc-browser-"));
  if (browserFolders.size === 0) process.once("exit", discardBrowserFolders);
  browserFolders.add(folder);
  return launchWithin(chromium, folder, { headless: true }).catch(() =>
    launchWithin(chromium, folder, { headless: true, channel: "chrome" }),
  );
};

const settle = async (page) => {
  await page.waitForFunction(() => globalThis.auditState !== undefined, null, {
    timeout: 15000,
  });
  const state = await page.evaluate(() => globalThis.auditState);
  if (state !== "ready") throw new Error(state);
  await page.evaluate(() => globalThis.document.fonts.ready);
  await page.evaluate(
    () =>
      new Promise((done) =>
        globalThis.requestAnimationFrame(() =>
          globalThis.requestAnimationFrame(done),
        ),
      ),
  );
};

export const inspectPage = (page) =>
  page.evaluate(`(${inspectWindowFill.toString()})(globalThis.document)`);

export const withAuditServer = async (work) => {
  mkdirSync(join(root, "target"), { recursive: true });
  const output = mkdtempSync(join(root, "target/screen-audit-dist-"));
  try {
    const html = await buildAudit(output);
    const server = staticServer(output);
    await new Promise((done) => server.listen(0, "127.0.0.1", done));
    const origin = `http://127.0.0.1:${server.address().port}`;
    const browser = await launchBrowser();
    try {
      return await work({ browser, url: `${origin}${html}` });
    } finally {
      await browser.close();
      await new Promise((done) => server.close(done));
    }
  } finally {
    rmSync(output, { recursive: true, force: true });
  }
};

export const auditScenario = async (
  { browser, url },
  { scenario, size, theme, shot },
) => {
  const context = await browser.newContext({
    viewport: sizes[size],
    colorScheme: theme,
    locale: "ko-KR",
    timezoneId: "Asia/Seoul",
    reducedMotion: "reduce",
  });
  try {
    await context.route("**/*", (route) =>
      new URL(route.request().url()).origin === new URL(url).origin
        ? route.continue()
        : route.abort(),
    );
    const page = await context.newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(`${url}?s=${encodeURIComponent(scenario)}`);
    await settle(page);
    const findings = await inspectPage(page);
    if (shot !== undefined) await page.screenshot({ path: shot });
    return [
      ...findings,
      ...errors.map((detail) => ({ kind: "page-error", detail })),
    ];
  } finally {
    await context.close();
  }
};

export const scenarioIndex = async ({ browser, url }) => {
  const page = await browser.newPage();
  try {
    await page.goto(url);
    await page.waitForFunction(() => globalThis.auditState === "ready");
    return await page.evaluate(() => ({
      names: globalThis.auditNames,
      paths: globalThis.auditPaths,
    }));
  } finally {
    await page.close();
  }
};

const AUDIT_CONCURRENCY = 4;

export const runPooled = async (items, worker, limit = AUDIT_CONCURRENCY) => {
  const results = Array.from({ length: items.length });
  const next = { index: 0, failed: false };
  const slots = Math.min(limit, items.length);
  const workers = Array.from({ length: slots }, async () => {
    while (!next.failed && next.index < items.length) {
      const current = next.index;
      next.index += 1;
      try {
        results[current] = await worker(items[current], current);
      } catch (error) {
        next.failed = true;
        throw error;
      }
    }
  });
  const settled = await Promise.allSettled(workers);
  const rejected = settled.find((entry) => entry.status === "rejected");
  if (rejected !== undefined) throw rejected.reason;
  return results;
};

export const auditWith = async (target, options = {}) => {
  const names = options.scenarios ?? (await scenarioIndex(target)).names;
  const tasks = [];
  for (const scenario of names)
    for (const size of options.sizes ?? checkedSizes)
      for (const theme of options.themes ?? themes)
        tasks.push({ scenario, size, theme });
  return runPooled(
    tasks,
    async ({ scenario, size, theme }) => {
      const shot =
        options.shots === undefined
          ? undefined
          : join(options.shots, `${scenario}-${size}-${theme}.png`);
      const findings = await auditScenario(target, {
        scenario,
        size,
        theme,
        shot,
      }).catch((error) => [{ kind: "scenario-error", detail: error.message }]);
      return { scenario, size, theme, findings };
    },
    options.concurrency ?? AUDIT_CONCURRENCY,
  );
};

export const auditAll = (options = {}) =>
  withAuditServer((target) => auditWith(target, options));

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const label = process.argv[2] ?? "current";
  const shots = join(root, "target/screen-audit", label);
  mkdirSync(shots, { recursive: true });
  const results = await auditAll({
    shots,
    sizes: ["wide", "medium", "tall"],
  });
  const failing = results.filter((row) => row.findings.length !== 0);
  for (const row of failing)
    process.stdout.write(
      `${row.scenario} ${row.size} ${row.theme}: ${JSON.stringify(row.findings)}\n`,
    );
  process.stdout.write(
    `screen-audit: ${results.length} 화면, 위반 ${failing.length}, 스크린샷 ${shots}\n`,
  );
  process.exitCode = failing.length === 0 ? 0 : 1;
}
