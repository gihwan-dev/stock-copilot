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

const center = async (locator) => {
  const box = await locator.boundingBox();
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
};

const splitFrame = async (page, frame) => {
  const content = await frame
    .locator(".flexlayout__tabset_content, .flexlayout__tab_content")
    .first()
    .boundingBox();
  await drag(
    page,
    page
      .locator(".flexlayout__tab_button", { hasText: "경제와 산업 동향" })
      .first(),
    { x: content.x + content.width - 6, y: content.y + content.height / 2 },
  );
};

const groupTab = async (page, frame, name) => {
  await frame
    .locator(".flexlayout__tab_button", { hasText: name })
    .first()
    .click({ button: "right" });
  await page.getByText("새 그룹에 추가", { exact: true }).first().click();
  await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
};

const pills = (page) =>
  page.evaluate(
    () =>
      [...globalThis.document.querySelectorAll(".flexlayout__group_pill")]
        .length,
  );

const run = async (browser, url, offset, grouped = "plain") => {
  const { context, page, frame, anchor } = await floatingFrame(browser, url);
  try {
    await splitFrame(page, frame);
    if (grouped === "grouped") {
      await groupTab(page, frame, "새 종목 후보");
      await groupTab(page, frame, "경제와 산업 동향");
    }
    const pillsBefore = await pills(page);
    const before = await groups(page);
    const sets = await frame.locator(".flexlayout__tabset").count();
    const target =
      offset === "self"
        ? await center(frame.locator(".flexlayout__tabset").last())
        : { x: anchor.x + offset, y: anchor.y + 250 };
    await drag(
      page,
      frame.locator(".flexlayout__float_window_drag_handle").first(),
      target,
    );
    return {
      before,
      sets,
      pills: [pillsBefore, await pills(page)],
      after: await groups(page),
    };
  } finally {
    await context.close();
  }
};

test("여러 그룹이 있는 독립 프레임도 손잡이로 다른 프레임 가운데에 합치거나 가장자리에 붙인다", async () => {
  const results = await withAuditServer(async ({ browser, url }) => ({
    center: await run(browser, url, 260),
    edge: await run(browser, url, 6),
    self: await run(browser, url, "self"),
    grouped: await run(browser, url, 260, "grouped"),
  }));
  for (const mode of ["center", "edge", "self", "grouped"]) {
    assert.equal(results[mode].sets, 2);
    assert.deepEqual(results[mode].before.floating, [
      ["새 종목 후보", "경제와 산업 동향"],
    ]);
  }
  assert.deepEqual(results.center.after.floating, []);
  assert.deepEqual(results.center.after.docked[0], [
    "총평가",
    "새 종목 후보",
    "경제와 산업 동향",
  ]);
  assert.deepEqual(results.edge.after.floating, []);
  assert.deepEqual(results.edge.after.docked.slice(0, 3), [
    ["새 종목 후보"],
    ["경제와 산업 동향"],
    ["총평가"],
  ]);
  assert.deepEqual(results.self.after, results.self.before);
  assert.deepEqual(results.grouped.pills, [2, 2]);
  assert.deepEqual(results.grouped.after.floating, []);
  assert.deepEqual(results.grouped.after.docked[0], [
    "총평가",
    "새 종목 후보",
    "경제와 산업 동향",
  ]);
});
