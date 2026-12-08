import assert from "node:assert/strict";
import test from "node:test";
import {
  runPooled,
  sizes,
  withAuditServer,
} from "../../../harness/screen-audit/run.mjs";

const headed = [
  ["settings-basic", "현황으로"],
  ["briefings-ready", "현황으로"],
  ["orders-ready", "현황으로"],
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
  await page.evaluate(() => globalThis.document.fonts.ready);
  await page.evaluate(
    () =>
      new Promise((done) =>
        globalThis.requestAnimationFrame(() =>
          globalThis.requestAnimationFrame(done),
        ),
      ),
  );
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

const sheetHandle = (page) =>
  page.getByRole("separator", { name: "채팅 너비 조절" });
const topSheetHandle = (page) =>
  page.getByRole("separator", { name: "채팅 높이 조절" });
const panelBox = (page) =>
  page.locator("[data-assistant-window]").boundingBox();
const windowBox = panelBox;
const frameBox = (page) =>
  page.locator('aside[aria-label="AI 채팅"]').boundingBox();
const sheetMinimum = 448;
const sheetMaximum = 0.85;
const widthKeys = { default: [], narrowest: ["End"], widest: ["Home"] };

const setWidth = async (page, width) => {
  for (const key of widthKeys[width]) await sheetHandle(page).press(key);
};

const widthHolds = async (page, width) => {
  const panel = await panelBox(page);
  const frame = await frameBox(page);
  const widest = Math.max(sheetMinimum, frame.width * sheetMaximum);
  if (width === "narrowest") return Math.abs(panel.width - sheetMinimum) <= 1;
  if (width === "widest") return Math.abs(panel.width - widest) <= 2;
  return panel.width >= sheetMinimum - 1 && panel.width <= widest + 2;
};

const openChat = async (page) => {
  await page.click("[data-chat-launcher]");
  await page.locator("aside textarea").last().waitFor();
};

test("the open chat panel leaves every page header button reachable at the minimum window", async () => {
  await withAuditServer(async (target) => {
    const cases = [];
    for (const size of ["minimum", "medium", "wide"])
      for (const [scenario, label] of headed)
        for (const width of Object.keys(widthKeys))
          cases.push({ size, scenario, label, width });
    await runPooled(cases, async ({ size, scenario, label, width }) => {
      const name = `${scenario} ${size} ${width}`;
      const { context, page } = await openPage(target, scenario, size);
      try {
        assert.equal(await reachable(page, label), "reachable");
        await openChat(page);
        await setWidth(page, width);
        assert.ok(await widthHolds(page, width), name);
        assert.equal(await reachable(page, label), "reachable", name);
      } finally {
        await context.close();
      }
    });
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
          .locator("[data-chat-launcher-bar]")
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
      if (grow === "long-title") {
        const unit = `${title.textContent.trim()} `;
        const wrapped = () =>
          header.getBoundingClientRect().height > single &&
          title.getBoundingClientRect().height >= titleLine * 2;
        for (let count = 2; count <= 120 && !wrapped(); count += 1)
          title.textContent = unit.repeat(count).trim();
      } else {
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
    const cases = [];
    for (const size of ["minimum", "medium", "wide"])
      for (const [scenario, label] of wrappedHeaders)
        for (const [cause, line] of wrapCauses)
          for (const width of ["narrowest", "widest"])
            cases.push({ size, scenario, label, cause, line, width });
    await runPooled(
      cases,
      async ({ size, scenario, label, cause, line, width }) => {
        const name = `${scenario} ${size} ${cause} ${width}`;
        const { context, page } = await openPage(target, scenario, size);
        try {
          await openChat(page);
          await setWidth(page, width);
          const before = await panelBox(page);
          const header = await wrapHeader(page, label, cause);
          assert.equal(header.grown, "two-lines", name);
          assert.equal(header.line, line, name);
          assert.equal(header.right, "right-end", name);
          const panel = await panelBox(page);
          assert.ok(await widthHolds(page, width), name);
          assert.ok(panel.y >= header.bottom, name);
          assert.ok(panel.y > before.y, name);
          assert.equal(await reachable(page, label), "reachable", name);
        } finally {
          await context.close();
        }
      },
    );
  });
});

const passThrough = (page, limit) =>
  page.evaluate((right) => {
    const frame = globalThis.document.querySelector(
      'aside[aria-label="AI 채팅"]',
    );
    const top = frame.getBoundingClientRect().top;
    const launcher = globalThis.document
      .querySelector("[data-chat-launcher-bar]")
      ?.getBoundingClientRect();
    const apart = (rect) =>
      launcher === undefined ||
      rect.right <= launcher.left ||
      rect.left >= launcher.right ||
      rect.bottom <= launcher.top ||
      rect.top >= launcher.bottom;
    const targets = [
      ...globalThis.document.querySelectorAll(
        "main button, main a, main [role=switch], main input",
      ),
    ].filter((item) => {
      const rect = item.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      return (
        rect.width > 0 &&
        rect.height > 0 &&
        y > top &&
        y < globalThis.innerHeight &&
        x > 0 &&
        x < globalThis.innerWidth &&
        (right === null || rect.right <= right) &&
        apart(rect)
      );
    });
    const blocked = targets.filter((item) => {
      const rect = item.getBoundingClientRect();
      const hit = globalThis.document.elementFromPoint(
        rect.left + rect.width / 2,
        rect.top + rect.height / 2,
      );
      return hit !== null && frame.contains(hit);
    });
    for (const item of globalThis.document.querySelectorAll("[data-probe]"))
      item.removeAttribute("data-probe");
    targets
      .find((item) => !blocked.includes(item))
      ?.setAttribute("data-probe", "");
    return {
      checked: targets.length,
      blocked: blocked.map(
        (item) => item.textContent.trim() || item.outerHTML.slice(0, 80),
      ),
    };
  }, limit);

test("the chat frame passes page clicks beside the open sheet and everywhere when the chat is closed", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "wide"]) {
      const checked = { closed: 0, open: 0 };
      for (const [scenario] of headed) {
        const name = `${scenario} ${size}`;
        const { context, page } = await openPage(target, scenario, size);
        try {
          const closed = await passThrough(page, null);
          assert.deepEqual(closed.blocked, [], `${name} closed`);
          checked.closed += closed.checked;
          if (closed.checked > 0)
            await page.locator("[data-probe]").click({ trial: true });
          await openChat(page);
          await setWidth(page, "narrowest");
          const sheet = await panelBox(page);
          const open = await passThrough(page, sheet.x - 12);
          assert.deepEqual(open.blocked, [], `${name} open`);
          checked.open += open.checked;
          if (open.checked > 0)
            await page.locator("[data-probe]").click({ trial: true });
        } finally {
          await context.close();
        }
      }
      assert.ok(checked.closed > 0, size);
      assert.ok(checked.open > 0, size);
    }
  });
});

test("the sheet width is saved only by the user's drag, keys or double-click reset and survives a narrow window", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(target, "home-ready", "wide");
    try {
      const stored = () =>
        page.evaluate(() =>
          globalThis.localStorage.getItem("stock-copilot.chat-sheet-share"),
        );
      await openChat(page);
      assert.equal(await stored(), null);
      const initial = await panelBox(page);
      await sheetHandle(page).press("ArrowLeft");
      const keyed = await stored();
      assert.notEqual(keyed, null);
      await sheetHandle(page).dblclick();
      assert.ok(Math.abs((await panelBox(page)).width - initial.width) <= 1);
      assert.equal(await stored(), "50");
      const handle = await sheetHandle(page).boundingBox();
      const y = handle.y + handle.height / 2;
      await page.mouse.move(handle.x + handle.width / 2, y);
      await page.mouse.down();
      await page.mouse.move(handle.x + 100, y, { steps: 8 });
      await page.mouse.up();
      const dragged = await stored();
      assert.notEqual(dragged, "50");
      const chosen = await panelBox(page);
      assert.ok(chosen.width > sheetMinimum + 1);
      await page.setViewportSize(sizes.minimum);
      await page.waitForFunction(
        (wide) => globalThis.innerWidth < wide,
        sizes.wide.width,
      );
      await page.waitForTimeout(200);
      assert.ok(Math.abs((await panelBox(page)).width - sheetMinimum) <= 1);
      assert.equal(await stored(), dragged);
      const storedLayoutBeforeClick = await page.evaluate(() =>
        globalThis.localStorage.getItem("stock-copilot.chat-float-layout"),
      );
      const narrowHandle = await sheetHandle(page).boundingBox();
      await page.mouse.click(
        narrowHandle.x + narrowHandle.width / 2,
        narrowHandle.y + narrowHandle.height / 2,
      );
      const focusedEdge = await page.evaluate(
        () =>
          globalThis.document.activeElement?.getAttribute(
            "data-assistant-resize",
          ) ?? null,
      );
      assert.equal(focusedEdge, "left");
      const dragHandleBox = await page
        .locator("[data-chat-drag-handle]")
        .boundingBox();
      await page.mouse.click(
        dragHandleBox.x + dragHandleBox.width / 2,
        dragHandleBox.y + dragHandleBox.height / 2,
      );
      assert.equal(await stored(), dragged);
      assert.equal(
        await page.evaluate(() =>
          globalThis.localStorage.getItem("stock-copilot.chat-float-layout"),
        ),
        storedLayoutBeforeClick,
      );
      await page.reload();
      await page.waitForFunction(() => globalThis.auditState === "ready");
      await openChat(page);
      assert.equal(await stored(), dragged);
      await page.setViewportSize(sizes.wide);
      await page.waitForFunction(
        (wide) => globalThis.innerWidth === wide,
        sizes.wide.width,
      );
      await page.waitForTimeout(200);
      assert.ok(Math.abs((await panelBox(page)).width - chosen.width) <= 1);
      assert.equal(await stored(), dragged);
    } finally {
      await context.close();
    }
  });
});

const orderInSpotlight = (page) =>
  page.evaluate(() => {
    const card = globalThis.document.querySelector("[data-spotlight]");
    const order = [...(card?.querySelectorAll("button") ?? [])].find(
      (item) => item.textContent.trim() === "주문",
    );
    if (order === undefined) return "missing";
    const box = order.getBoundingClientRect();
    const hit = globalThis.document.elementFromPoint(
      box.left + box.width / 2,
      box.top + box.height / 2,
    );
    return hit !== null && order.contains(hit) ? "reachable" : "covered";
  });

test("asking to see the signal cards folds the sheet and brings the requested order button into view", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["wide", "minimum"]) {
      const { context, page } = await openPage(target, "home-ready", size);
      try {
        const stored = () =>
          page.evaluate(() =>
            globalThis.localStorage.getItem("stock-copilot.chat-sheet-share"),
          );
        await openChat(page);
        await setWidth(page, "widest");
        const chosen = await panelBox(page);
        const share = await stored();
        await page.locator("aside textarea").last().fill("draft-kept");
        await page.evaluate(() =>
          globalThis.__TAURI_INTERNALS__.invoke("plugin:event|emit", {
            event: "ui-event",
            payload: { AiApprovalRequested: "proposal-1" },
          }),
        );
        await page.evaluate(() =>
          globalThis.document.dispatchEvent(
            new globalThis.Event("stock-copilot:show-signals"),
          ),
        );
        await page.locator("[data-spotlight]").waitFor();
        await page.waitForTimeout(200);
        assert.equal(
          await page.locator("aside textarea").last().isVisible(),
          false,
          size,
        );
        assert.equal(await orderInSpotlight(page), "reachable", size);
        await openChat(page);
        assert.equal(
          await page.locator("aside textarea").last().inputValue(),
          "draft-kept",
          size,
        );
        assert.ok(
          Math.abs((await panelBox(page)).width - chosen.width) <= 1,
          size,
        );
        assert.equal(await stored(), share, size);
      } finally {
        await context.close();
      }
    }
  });
});

const installApprovalChat = (page, proposal) =>
  page.evaluate((targetProposal) => {
    const internals = globalThis.__TAURI_INTERNALS__;
    const original = internals.invoke;
    internals.invoke = (command, args, options) => {
      if (command !== "send_chat_message")
        return original(command, args, options);
      const { request, onChunk } = args;
      const send = (sequence, chunk) =>
        onChunk.onmessage({ sequence, turn_id: request.turn_id, chunk });
      send(1, {
        ToolCallStarted: {
          server: "stock-copilot",
          tool: "app_request_order_approval",
        },
      });
      send(2, {
        ToolCallFinished: {
          server: "stock-copilot",
          tool: "app_request_order_approval",
          status: "Succeeded",
        },
      });
      send(3, { TextDelta: { text: "신호 카드에서 확인해 주세요" } });
      send(4, {
        Done: {
          session_id: request.session_id,
          turn_id: request.turn_id,
          run_id: request.run_id,
          mode: "FreshAnalysis",
          actual_model: null,
          first_token_latency_ms: 10,
          finished_at_unix_seconds: "1",
        },
      });
      original("plugin:event|emit", {
        event: "ui-event",
        payload: { AiApprovalRequested: targetProposal },
      });
      return Promise.resolve({
        session_id: request.session_id,
        turn_id: request.turn_id,
        run_id: request.run_id,
        status: "Completed",
        mode: "FreshAnalysis",
        actual_model: null,
        first_token_latency_ms: null,
        resets_at_unix_seconds: null,
        failure_reason: null,
      });
    };
  }, proposal);

const askApprovalInChat = async (page, proposal) => {
  await installApprovalChat(page, proposal);
  await openChat(page);
  await page.locator("aside textarea").last().fill("매도 제안 올려 줘");
  await page.locator("aside").getByRole("button", { name: "보내기" }).click();
  const show = page
    .locator("aside")
    .getByRole("button", { name: "신호 카드 보기" });
  await show.waitFor();
  return show;
};

test("clicking show signal cards from another screen opens the signals dock tab and brings the order button into view", async () => {
  const awayScreens = [
    "settings-basic",
    "instrument-detail",
    "briefing-latest",
    "orders-ready",
    "transactions-ready",
  ];
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "medium", "wide"])
      for (const scenario of awayScreens) {
        const name = `${scenario} ${size}`;
        const { context, page } = await openPage(target, scenario, size);
        try {
          const show = await askApprovalInChat(page, "proposal-2");
          await show.click();
          await page.locator("[data-spotlight]").waitFor();
          await page.waitForTimeout(200);
          assert.equal(
            await page.locator("aside textarea").last().isVisible(),
            false,
            name,
          );
          assert.ok(
            (await page.locator("[data-spotlight]").textContent()).includes(
              "예시바이오",
            ),
            name,
          );
          assert.equal(await orderInSpotlight(page), "reachable", name);
        } finally {
          await context.close();
        }
      }
  });
});

test("clicking show signal cards after the 4s spotlight fades still re-lights and reveals the requested order button", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "wide"]) {
      const { context, page } = await openPage(target, "home-ready", size);
      try {
        await page.locator("#flexlayout-tabbutton-signals").click();
        await page.getByText("예시바이오").first().waitFor();
        const show = await askApprovalInChat(page, "proposal-2");
        await page.locator("[data-spotlight]").waitFor();
        await page.locator("[data-spotlight]").waitFor({
          state: "detached",
          timeout: 6000,
        });
        await show.click();
        await page.locator("[data-spotlight]").waitFor();
        await page.waitForTimeout(200);
        assert.equal(
          await page.locator("aside textarea").last().isVisible(),
          false,
          size,
        );
        assert.ok(
          (await page.locator("[data-spotlight]").textContent()).includes(
            "예시바이오",
          ),
          size,
        );
        assert.equal(await orderInSpotlight(page), "reachable", size);
      } finally {
        await context.close();
      }
    }
  });
});

test("floating chat window drags freely in 2D, resizes vertically, persists across reload, and resets on double-click", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(target, "home-ready", "wide");
    try {
      await openChat(page);
      await page.locator("aside textarea").last().fill("drag-keeps-draft");
      const before = await windowBox(page);
      const handle = await page
        .locator("[data-chat-drag-handle]")
        .boundingBox();
      await page.mouse.move(
        handle.x + handle.width / 2,
        handle.y + handle.height / 2,
      );
      await page.mouse.down();
      await page.mouse.move(
        handle.x + handle.width / 2 - 220,
        handle.y + handle.height / 2 + 48,
        { steps: 8 },
      );
      await page.mouse.up();
      await page.waitForTimeout(100);
      const moved = await windowBox(page);
      assert.ok(moved.x < before.x - 100);
      assert.ok(Math.abs(moved.width - before.width) <= 8);
      assert.equal(
        await page.locator("aside textarea").last().inputValue(),
        "drag-keeps-draft",
      );
      const topSep = await topSheetHandle(page).boundingBox();
      await page.mouse.move(
        topSep.x + topSep.width / 2,
        topSep.y + topSep.height / 2,
      );
      await page.mouse.down();
      await page.mouse.move(
        topSep.x + topSep.width / 2,
        topSep.y + topSep.height / 2 + 120,
        { steps: 8 },
      );
      await page.mouse.up();
      await page.waitForTimeout(100);
      const resized = await windowBox(page);
      assert.ok(resized.height < moved.height - 60);
      assert.ok(resized.y > moved.y + 60);
      const ariaState = await page.evaluate(() =>
        [
          ...globalThis.document.querySelectorAll("[data-assistant-resize]"),
        ].map((el) => ({
          edge: el.getAttribute("data-assistant-resize"),
          min: el.getAttribute("aria-valuemin"),
          max: el.getAttribute("aria-valuemax"),
          now: el.getAttribute("aria-valuenow"),
        })),
      );
      assert.equal(ariaState.length, 4);
      for (const item of ariaState) {
        assert.equal(item.min, "0", JSON.stringify(item));
        assert.equal(item.max, "100", JSON.stringify(item));
        const numeric = Number(item.now);
        assert.ok(
          Number.isInteger(numeric) && numeric >= 0 && numeric <= 100,
          JSON.stringify(item),
        );
      }
      const topNow = Number(
        ariaState.find((item) => item.edge === "top")?.now ?? "0",
      );
      assert.ok(topNow > 3, JSON.stringify(ariaState));
      const storedLayout = await page.evaluate(() =>
        globalThis.localStorage.getItem("stock-copilot.chat-float-layout"),
      );
      assert.notEqual(storedLayout, null);
      await page.reload();
      await page.waitForFunction(() => globalThis.auditState === "ready");
      await openChat(page);
      const restored = await windowBox(page);
      assert.ok(Math.abs(restored.x - resized.x) <= 8);
      assert.ok(Math.abs(restored.y - resized.y) <= 8);
      assert.ok(Math.abs(restored.height - resized.height) <= 8);
      await page.locator("aside textarea").last().fill("draft-survives-reset");
      await page.locator("[data-chat-drag-handle]").dblclick();
      await page.waitForTimeout(100);
      const reset = await windowBox(page);
      assert.ok(Math.abs(reset.x - before.x) <= 4);
      assert.ok(Math.abs(reset.width - before.width) <= 4);
      assert.ok(Math.abs(reset.height - before.height) <= 6);
      assert.equal(
        await page.locator("aside textarea").last().inputValue(),
        "draft-survives-reset",
      );
    } finally {
      await context.close();
    }
  });
});

test("shortened floating chat leaves empty background above its edges clickable and releases drag on window blur", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(target, "home-ready", "wide");
    try {
      await openChat(page);
      await topSheetHandle(page).press("End");
      await page.waitForTimeout(100);
      const win = await windowBox(page);
      const frame = await frameBox(page);
      assert.ok(win.y > frame.y + 80);
      const hitAboveEdges = await page.evaluate(
        ({ xLeft, xRight, yAbove }) => {
          const aside = globalThis.document.querySelector(
            'aside[aria-label="AI 채팅"]',
          );
          const leftHit = globalThis.document.elementFromPoint(xLeft, yAbove);
          const rightHit = globalThis.document.elementFromPoint(xRight, yAbove);
          return {
            leftBlocked: leftHit !== null && aside.contains(leftHit),
            rightBlocked: rightHit !== null && aside.contains(rightHit),
          };
        },
        {
          xLeft: Math.round(win.x),
          xRight: Math.round(win.x + win.width - 1),
          yAbove: Math.round(win.y - 24),
        },
      );
      assert.deepEqual(hitAboveEdges, {
        leftBlocked: false,
        rightBlocked: false,
      });
      const aboveTarget = await page.evaluate((chatTop) => {
        const aside = globalThis.document.querySelector(
          'aside[aria-label="AI 채팅"]',
        );
        const tab = [
          ...globalThis.document.querySelectorAll(
            'main [role="tab"], main button',
          ),
        ].find((el) => {
          const r = el.getBoundingClientRect();
          return (
            r.width > 0 &&
            r.height > 0 &&
            r.bottom < chatTop - 20 &&
            r.top > 60 &&
            r.right > 600
          );
        });
        if (tab === undefined) return null;
        const r = tab.getBoundingClientRect();
        const hit = globalThis.document.elementFromPoint(
          r.left + r.width / 2,
          r.top + r.height / 2,
        );
        return {
          x: r.left + r.width / 2,
          y: r.top + r.height / 2,
          blocked: hit !== null && aside.contains(hit),
        };
      }, win.y);
      assert.notEqual(aboveTarget, null);
      assert.equal(aboveTarget.blocked, false);
      await page.mouse.click(aboveTarget.x, aboveTarget.y);

      const handle = await page
        .locator("[data-chat-drag-handle]")
        .boundingBox();
      await page.mouse.move(
        handle.x + handle.width / 2,
        handle.y + handle.height / 2,
      );
      await page.mouse.down();
      await page.mouse.move(
        handle.x + handle.width / 2 - 80,
        handle.y + handle.height / 2,
        { steps: 4 },
      );
      await page.evaluate(() => {
        globalThis.dispatchEvent(new globalThis.Event("blur"));
      });
      const afterBlur = await windowBox(page);
      await page.mouse.move(
        handle.x + handle.width / 2 - 260,
        handle.y + handle.height / 2,
        { steps: 4 },
      );
      await page.mouse.up();
      const afterMove = await windowBox(page);
      assert.ok(Math.abs(afterMove.x - afterBlur.x) <= 2);
    } finally {
      await context.close();
    }
  });
});

test("minimum-height floating chat keeps composer and send button inside bounds with multiple quotes and expanded notice", async () => {
  await withAuditServer(async (target) => {
    for (const size of ["minimum", "wide"]) {
      const { context, page } = await openPage(target, "home-ready", size);
      try {
        await openChat(page);
        await topSheetHandle(page).press("End");
        await page.waitForTimeout(100);
        const noticeToggle = page
          .locator("[data-assistant-window]")
          .getByRole("button", { name: /투자 자료/ });
        if ((await noticeToggle.count()) > 0) await noticeToggle.click();
        await page.evaluate(() => {
          const targetNode = globalThis.document.querySelector(
            "[data-assistant-shell]",
          );
          for (const sample of [
            "예시전자 005930 첫 번째 인용 항목입니다",
            "예시바이오 207940 두 번째 인용 항목입니다",
            "예시금융 105560 세 번째 인용 항목입니다",
            "예시반도체 000660 네 번째 인용 항목입니다",
          ]) {
            const dt = new globalThis.DataTransfer();
            dt.setData("text/plain", sample);
            targetNode.dispatchEvent(
              new globalThis.DragEvent("drop", {
                bubbles: true,
                cancelable: true,
                dataTransfer: dt,
              }),
            );
          }
        });
        await page.waitForFunction(
          () =>
            globalThis.document.querySelectorAll(
              'aside[aria-label="AI 채팅"] button[aria-label="인용 지우기"]',
            ).length >= 4,
        );
        const win = await windowBox(page);
        const scrollBox = await page
          .locator("[data-assistant-window] [data-scroll-viewport]")
          .first()
          .boundingBox();
        const textarea = page.locator("aside textarea").last();
        const send = page
          .locator("[data-assistant-window]")
          .getByRole("button", { name: "보내기" });
        await textarea.fill("최소 높이 전송 확인");
        const inputBox = await textarea.boundingBox();
        const sendBox = await send.boundingBox();
        const diag = JSON.stringify({
          size,
          win,
          scrollBox,
          inputBox,
          sendBox,
        });
        assert.ok(scrollBox.height >= 80, diag);
        assert.ok(inputBox.y >= win.y, diag);
        assert.ok(inputBox.y + inputBox.height <= win.y + win.height + 1, diag);
        assert.ok(sendBox.y >= win.y, diag);
        assert.ok(sendBox.y + sendBox.height <= win.y + win.height + 1, diag);
        await send.click({ trial: true });
      } finally {
        await context.close();
      }
    }
  });
});

test("Korean IME Ctrl+Shift+C enters context picker and HUD stays within 960x640 viewport", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(target, "home-ready", "minimum");
    try {
      await page.evaluate(() => {
        globalThis.document.dispatchEvent(
          new globalThis.KeyboardEvent("keydown", {
            key: "ㅊ",
            code: "KeyC",
            ctrlKey: true,
            shiftKey: true,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
      const hudCard = page.locator("[data-context-picker-hud] > div");
      const hudStatus = page.locator(
        '[data-context-picker-hud] [role="status"][aria-live="polite"]',
      );
      await hudStatus.waitFor();
      assert.equal(
        await hudStatus.locator("[data-context-picker-cancel]").count(),
        0,
      );
      await page.locator("[data-context-picker-canvas]").waitFor();
      const scopeCard = page.locator('[data-context-scope="card"]').first();
      await scopeCard.waitFor();
      const cardBox = await scopeCard.boundingBox();
      await page.mouse.move(
        cardBox.x + cardBox.width / 2,
        cardBox.y + cardBox.height / 2,
      );
      const hudBox = await hudCard.boundingBox();
      const cancelBox = await page
        .locator("[data-context-picker-cancel]")
        .boundingBox();
      assert.ok(hudBox.x >= 0);
      assert.ok(hudBox.x + hudBox.width <= sizes.minimum.width + 1);
      assert.ok(cancelBox.width >= 32);
      assert.ok(cancelBox.x + cancelBox.width <= hudBox.x + hudBox.width + 1);
      await page.click("[data-context-picker-cancel]");
      await page
        .locator("[data-context-picker-canvas]")
        .waitFor({ state: "detached" });
    } finally {
      await context.close();
    }
  });
});

test("crosshair context picker highlights hovered scopes, blocks underlying clicks, delivers hierarchical quotes to chat, and exits on Escape or cancel", async () => {
  await withAuditServer(async (target) => {
    const { context, page } = await openPage(target, "home-ready", "wide");
    try {
      const scopeItem = page.locator('[data-context-scope="item"]').first();
      await scopeItem.waitFor();
      const itemBox = await scopeItem.boundingBox();
      await page.click("[data-context-picker-trigger]");
      await page.locator("[data-context-picker-canvas]").waitFor();
      await page.locator("[data-context-picker-hud]").waitFor();
      await page.mouse.move(
        itemBox.x + itemBox.width / 2,
        itemBox.y + itemBox.height / 2,
      );
      await page.waitForFunction(() =>
        (
          globalThis.document.querySelector("[data-context-picker-hud]")
            ?.textContent ?? ""
        ).includes("›"),
      );
      await page.keyboard.press("Escape");
      await page
        .locator("[data-context-picker-canvas]")
        .waitFor({ state: "detached" });
      assert.equal(
        await page.locator("aside textarea").last().isVisible(),
        false,
      );
      const card = page.locator('[data-context-scope="card"]').first();
      const cardBox = await card.boundingBox();
      await page.mouse.move(cardBox.x + 24, cardBox.y + 24);
      await page.keyboard.down("Control");
      await page.mouse.click(cardBox.x + 24, cardBox.y + 24);
      await page.keyboard.up("Control");
      await page.locator("[data-context-picker-canvas]").waitFor();
      const clickableInScope = scopeItem.locator("button").first();
      const clickBox =
        (await clickableInScope.count()) > 0
          ? await clickableInScope.boundingBox()
          : itemBox;
      await page.evaluate(() => {
        globalThis.__pickerMousedownCount = 0;
        const target =
          globalThis.document.querySelector(
            '[data-context-scope="item"] button',
          ) ?? globalThis.document.querySelector('[data-context-scope="item"]');
        target?.addEventListener("mousedown", () => {
          globalThis.__pickerMousedownCount += 1;
        });
      });
      await page.mouse.move(
        clickBox.x + clickBox.width / 2,
        clickBox.y + clickBox.height / 2,
      );
      await page.mouse.click(
        clickBox.x + clickBox.width / 2,
        clickBox.y + clickBox.height / 2,
      );
      await page
        .locator("[data-context-picker-canvas]")
        .waitFor({ state: "detached" });
      assert.equal(
        await page.evaluate(() => globalThis.__pickerMousedownCount),
        0,
      );
      await page.locator("aside textarea").last().waitFor();
      assert.equal(await page.getByRole("button", { name: "닫기" }).count(), 0);
      await page.waitForFunction(() =>
        (
          globalThis.document.querySelector('aside[aria-label="AI 채팅"]')
            ?.textContent ?? ""
        ).includes("›"),
      );
      await page
        .locator("aside")
        .getByRole("button", { name: "화면 요소 선택" })
        .click();
      await page.locator("[data-context-picker-hud]").waitFor();
      const secondTarget = await page.evaluate(() => {
        const win = globalThis.document
          .querySelector("[data-assistant-window]")
          ?.getBoundingClientRect();
        const items = [
          ...globalThis.document.querySelectorAll(
            '[data-context-scope="item"]',
          ),
        ];
        const candidate = items.slice(1).find((el) => {
          const r = el.getBoundingClientRect();
          return (
            r.width > 0 &&
            r.height > 0 &&
            (win === undefined || r.left + r.width / 2 < win.left - 8)
          );
        });
        if (candidate === undefined) return null;
        const r = candidate.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      });
      assert.notEqual(secondTarget, null);
      await page.mouse.move(secondTarget.x, secondTarget.y);
      await page.keyboard.down("Control");
      await page.mouse.click(secondTarget.x, secondTarget.y);
      await page.keyboard.up("Control");
      await page
        .locator("[data-context-picker-canvas]")
        .waitFor({ state: "detached" });
      await page.waitForFunction(
        () =>
          globalThis.document.querySelectorAll(
            'aside[aria-label="AI 채팅"] button[aria-label="인용 지우기"]',
          ).length >= 2,
      );
      await page
        .locator("aside")
        .getByRole("button", { name: "화면 요소 선택" })
        .click();
      await page.locator("[data-context-picker-hud]").waitFor();
      await page.click("[data-context-picker-cancel]");
      await page
        .locator("[data-context-picker-hud]")
        .waitFor({ state: "detached" });
    } finally {
      await context.close();
    }
  });
});
