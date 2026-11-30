import assert from "node:assert/strict";
import test from "node:test";
import { withAuditServer } from "../../../harness/screen-audit/run.mjs";

const groups = (page) =>
  page.evaluate(() => {
    const names = (scope) =>
      [...scope.querySelectorAll(".flexlayout__tab_button_content")].map(
        (node) => node.textContent,
      );
    const doc = globalThis.document;
    return {
      floating: [...doc.querySelectorAll(".flexlayout__float_window")].map(
        names,
      ),
      docked: [...doc.querySelectorAll(".flexlayout__tabset_tabbar_outer")]
        .filter((node) => node.closest(".flexlayout__float_window") === null)
        .map(names),
    };
  });

const drag = async (page, source, target) => {
  const box = await source.boundingBox();
  const start = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  for (let step = 1; step <= 12; step += 1) {
    await page.mouse.move(
      start.x + ((target.x - start.x) * step) / 12,
      start.y + ((target.y - start.y) * step) / 12,
    );
    await page.waitForTimeout(20);
  }
  await page.mouse.up();
  await page.waitForTimeout(200);
};

const floatingFrame = async (browser, url) => {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    locale: "ko-KR",
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  await page.goto(`${url}?s=home-ready`);
  await page.waitForFunction(() => globalThis.auditState === "ready", null, {
    timeout: 20000,
  });
  await page
    .locator(".flexlayout__tab_button", { hasText: "새 종목 후보" })
    .first()
    .click({ button: "right" });
  await page.getByText("독립 프레임으로 띄우기", { exact: true }).click();
  const frame = page.locator(".flexlayout__float_window").first();
  const header = await frame
    .locator(".flexlayout__float_window_header")
    .boundingBox();
  await page.mouse.move(header.x + header.width / 2, header.y + 4);
  await page.mouse.down();
  await page.mouse.move(header.x + header.width / 2 - 300, header.y + 120, {
    steps: 8,
  });
  await page.mouse.up();
  const anchor = await page
    .locator(".flexlayout__tab_button", { hasText: "총평가" })
    .first()
    .boundingBox();
  return { context, page, frame, anchor };
};

test("독립 프레임을 다른 프레임 가운데에 놓으면 그 프레임의 탭으로 합쳐진다", async () => {
  const results = await withAuditServer(async ({ browser, url }) => {
    const rows = {};
    for (const [mode, source, offset] of [
      ["frame-center", ".flexlayout__float_window_drag_handle", 260],
      ["frame-edge", ".flexlayout__float_window_drag_handle", 6],
      ["tab-center", ".flexlayout__tab_button", 260],
    ]) {
      const { context, page, frame, anchor } = await floatingFrame(
        browser,
        url,
      );
      try {
        rows[mode] = { before: await groups(page) };
        await drag(page, frame.locator(source).first(), {
          x: anchor.x + offset,
          y: anchor.y + 250,
        });
        rows[mode].after = await groups(page);
      } finally {
        await context.close();
      }
    }
    return rows;
  });
  for (const row of Object.values(results)) {
    assert.deepEqual(row.before.floating, [["새 종목 후보"]]);
    assert.deepEqual(row.after.floating, []);
  }
  assert.deepEqual(results["frame-center"].after.docked[0], [
    "총평가",
    "새 종목 후보",
  ]);
  assert.deepEqual(results["frame-edge"].after.docked.slice(0, 2), [
    ["새 종목 후보"],
    ["총평가"],
  ]);
  assert.deepEqual(results["tab-center"].after.docked[0], [
    "총평가",
    "새 종목 후보",
  ]);
});
