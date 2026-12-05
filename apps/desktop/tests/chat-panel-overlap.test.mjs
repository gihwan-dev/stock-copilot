import assert from "node:assert/strict";
import test from "node:test";
import { sizes, withAuditServer } from "../../../harness/screen-audit/run.mjs";

const headed = [
  ["settings-basic", "현황으로"],
  ["briefings-ready", "현황으로"],
  ["transactions-ready", "현황으로"],
  ["status-ready", "설정으로"],
  ["instrument-detail", "닫기"],
  ["home-ready", "위젯 추가"],
];

const openPage = async (target, scenario, size) => {
  const context = await target.browser.newContext({
    viewport: sizes[size],
    locale: "ko-KR",
    timezoneId: "Asia/Seoul",
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  await page.goto(`${target.url}?s=${encodeURIComponent(scenario)}`);
  await page.waitForFunction(() => globalThis.auditState !== undefined);
  assert.equal(await page.evaluate(() => globalThis.auditState), "ready");
  return { context, page };
};

const reachable = (page, label) =>
  page.evaluate((needle) => {
    const target = [...globalThis.document.querySelectorAll("main button")]
      .filter((item) => item.getBoundingClientRect().width > 0)
      .find(
        (item) =>
          item.textContent.trim() === needle ||
          item.getAttribute("aria-label") === needle,
      );
    if (target === undefined) return "missing";
    const box = target.getBoundingClientRect();
    const hit = globalThis.document.elementFromPoint(
      box.left + box.width / 2,
      box.top + box.height / 2,
    );
    return hit !== null && target.contains(hit) ? "reachable" : "covered";
  }, label);

const panelBox = (page) =>
  page.locator('aside[aria-label="AI 채팅"]').last().boundingBox();

test("the open chat panel leaves every page header button reachable at the minimum window", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "medium", "wide"])
      for (const [scenario, label] of headed)
        for (const extent of ["wide", "regular"]) {
          const { context, page } = await openPage(target, scenario, size);
          try {
            assert.equal(await reachable(page, label), "reachable");
            await page.click("[data-chat-launcher]");
            await page.locator("aside textarea").last().waitFor();
            if (extent === "regular")
              await page
                .getByRole("button", { name: "채팅 좁게 보기" })
                .click();
            const panel = await panelBox(page);
            assert.ok(panel.width > 300, `${scenario} ${size} ${extent}`);
            assert.equal(
              await reachable(page, label),
              "reachable",
              `${scenario} ${size} ${extent}`,
            );
          } finally {
            await context.close();
          }
        }
  });
});

test("the back-to-home button in settings still works with the chat panel open at the minimum window", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(
      target,
      "settings-basic",
      "minimum",
    );
    try {
      await page.click("[data-chat-launcher]");
      await page.locator("aside textarea").last().waitFor();
      await page
        .getByRole("button", { name: "현황으로" })
        .click({ trial: true });
      await page.getByRole("button", { name: "현황으로" }).click();
      await page.getByRole("heading", { level: 1, name: "설정" }).waitFor({
        state: "detached",
      });
      assert.equal(
        await page.locator("aside textarea").last().isVisible(),
        true,
      );
    } finally {
      await context.close();
    }
  });
});

test("the closed chat launcher covers no page button when the page is scrolled to its end at the minimum window", async () => {
  await withAuditServer(async (target) => {
    for (const [scenario] of headed) {
      const { context, page } = await openPage(target, scenario, "minimum");
      try {
        await page.evaluate(() => {
          for (const node of globalThis.document.querySelectorAll("main *"))
            if (node.scrollHeight > node.clientHeight + 1)
              node.scrollTop = node.scrollHeight;
        });
        await page.waitForTimeout(100);
        const launcher = await page
          .locator("[data-chat-launcher]")
          .boundingBox();
        const covered = await page.evaluate((box) => {
          const inside = (item) => {
            const rect = item.getBoundingClientRect();
            return (
              rect.width > 0 &&
              rect.left < box.x + box.width &&
              rect.right > box.x &&
              rect.top < box.y + box.height &&
              rect.bottom > box.y
            );
          };
          return [
            ...globalThis.document.querySelectorAll(
              "main button, main a, main [role=switch], main input",
            ),
          ]
            .filter(inside)
            .map(
              (item) => item.textContent.trim() || item.outerHTML.slice(0, 80),
            );
        }, launcher);
        assert.deepEqual(covered, [], scenario);
      } finally {
        await context.close();
      }
    }
  });
});
