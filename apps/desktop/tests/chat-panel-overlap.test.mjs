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

const wrappedHeaders = [
  ...headed.filter(([scenario]) => scenario !== "instrument-detail"),
  ["home-update-ready", "위젯 추가"],
  ["home-self-check", "위젯 추가"],
];

const wrapHeader = (page, label, cause) =>
  page.evaluate(
    ([needle, grow]) => {
      const header = globalThis.document.querySelector("main header:has(h1)");
      const title = header.querySelector("h1");
      const button = [...header.querySelectorAll("button")].find(
        (item) =>
          item.textContent.trim() === needle ||
          item.getAttribute("aria-label") === needle,
      );
      const single = header.getBoundingClientRect().height;
      const titleLine = title.getBoundingClientRect().height;
      if (grow === "long-title")
        title.textContent = `${title.textContent} `.repeat(40);
      else {
        const slot = [...header.children].find((item) => item.contains(button));
        const below = () =>
          button.getBoundingClientRect().top >=
          title.getBoundingClientRect().bottom;
        const add = (count) => {
          const extra = button.cloneNode(true);
          extra.textContent = `${title.textContent} ${count}`;
          slot.before(extra);
          return extra;
        };
        for (let count = 0; count < 40 && !below(); count += 1) add(count);
        const second = button.getBoundingClientRect().top;
        for (let count = 40; count < 80; count += 1) {
          const extra = add(count);
          if (button.getBoundingClientRect().top > second) {
            extra.remove();
            break;
          }
        }
      }
      const head = header.getBoundingClientRect();
      return {
        grown:
          head.height > single &&
          (grow === "more-buttons" ||
            title.getBoundingClientRect().height >= titleLine * 2)
            ? "two-lines"
            : "one-line",
        line:
          button.getBoundingClientRect().top >=
          title.getBoundingClientRect().bottom
            ? "below-title"
            : "beside-title",
        bottom: head.bottom,
        right:
          head.right - button.getBoundingClientRect().right <
          button.getBoundingClientRect().width * 2
            ? "right-end"
            : "left-side",
      };
    },
    [label, cause],
  );

const wrapCauses = [
  ["long-title", "beside-title"],
  ["more-buttons", "below-title"],
];

test("the open chat panel starts below a page header wrapped onto two lines by a long title or more buttons and leaves the header button reachable at minimum, medium and wide windows", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "medium", "wide"])
      for (const [scenario, label] of wrappedHeaders)
        for (const [cause, line] of wrapCauses)
          for (const extent of ["wide", "regular"]) {
            const name = `${scenario} ${size} ${cause} ${extent}`;
            const { context, page } = await openPage(target, scenario, size);
            try {
              await page.click("[data-chat-launcher]");
              await page.locator("aside textarea").last().waitFor();
              if (extent === "regular")
                await page
                  .getByRole("button", { name: "채팅 좁게 보기" })
                  .click();
              const before = await panelBox(page);
              const header = await wrapHeader(page, label, cause);
              assert.equal(header.grown, "two-lines", name);
              assert.equal(header.line, line, name);
              assert.equal(header.right, "right-end", name);
              const panel = await panelBox(page);
              assert.ok(panel.width > 300, name);
              assert.ok(panel.y >= header.bottom, name);
              assert.ok(panel.y > before.y, name);
              assert.equal(await reachable(page, label), "reachable", name);
            } finally {
              await context.close();
            }
          }
  });
});
