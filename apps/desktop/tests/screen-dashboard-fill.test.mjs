import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { expect } from "@playwright/test";
import { build } from "vite";
import {
  launchBrowser,
  sizes,
  withAuditServer,
} from "../../../harness/screen-audit/run.mjs";
import { desktopRoot } from "./paths.mjs";

const tabs = {
  briefing: "오늘 브리핑",
  positions: "보유 종목",
  allocation: "자산배분과 쏠림",
  holdings: "보유 자산 평가",
  candidates: "새 종목 후보",
  economy: "경제와 산업 동향",
};

const tab = (page, widget) =>
  page.getByRole("tab", { name: tabs[widget], exact: true });

const activate = async (page, widget) => {
  const target = tab(page, widget);
  await target.press("Enter");
  await expect(target).toHaveAttribute("aria-selected", "true");
};

const report = (page, widget) => page.locator("#" + widget);

const evidence = (scope) =>
  scope.getByRole("button", { name: "근거 자료 1건" });

const open = async ({ browser, url }, scenario, clock = "real") => {
  const page = await browser.newPage({ viewport: sizes.minimum });
  page.setDefaultTimeout(5000);
  if (clock === "fake") await page.clock.install();
  await page.goto(url + "?s=" + scenario);
  await page.waitForFunction(() => globalThis.auditState === "ready");
  await page.locator("[data-dock-workspace]").waitFor();
  return page;
};

test("대시보드의 조사 바로가기와 마지막 근거까지 키보드로 이동한다", async () => {
  await withAuditServer(async (target) => {
    const page = await open(target, "home-ready");
    try {
      await activate(page, "briefing");
      const briefing = report(page, "daily-briefing");
      const briefingSources = briefing.getByRole("button", {
        name: "브리핑 근거 자료",
      });
      await expect(briefingSources).toHaveAttribute("aria-expanded", "false");
      await briefingSources.press("Enter");
      await expect(briefingSources).toHaveAttribute("aria-expanded", "true");
      await briefingSources.press("Enter");
      await expect(
        briefing.getByText("만든 시각", { exact: true }),
      ).toBeVisible();

      await activate(page, "holdings");
      const holdings = report(page, "holdings");
      await expect(holdings.getByText("005930", { exact: true })).toBeVisible();
      await expect(evidence(holdings)).toHaveAttribute(
        "aria-expanded",
        "false",
      );
      await holdings
        .getByRole("link", { name: "[1]", exact: true })
        .press("Enter");
      await expect(holdings.locator("#holdings-1")).toBeFocused();
      await expect(evidence(holdings)).toHaveAttribute("aria-expanded", "true");
      await expect(
        holdings.getByRole("link", { name: /원문 열기/u }),
      ).toHaveCount(0);

      await activate(page, "economy");
      const economy = report(page, "economy");
      const last = economy.getByText(
        "설비 투자가 큰 제조업에서는 이자 비용과 신규 수주를 함께 살펴야 합니다.",
        { exact: true },
      );
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport();

      await page.evaluate(() => {
        const ipc = globalThis.__TAURI_INTERNALS__;
        const invoke = ipc.invoke.bind(ipc);
        globalThis.observedOriginals = [];
        ipc.invoke = (command, ...args) => {
          if (command === "open_external")
            globalThis.observedOriginals.push(args[0].request.url);
          return invoke(command, ...args);
        };
      });
      await evidence(economy).press("Enter");
      await economy.getByRole("link", { name: /원문 열기/u }).press("Enter");
      await expect
        .poll(() => page.evaluate(() => globalThis.observedOriginals))
        .toEqual(["https://example.org/report"]);
    } finally {
      await page.close();
    }
  });
});

test("한 조사가 실패해도 보관된 분석과 근거는 열리고 갱신 중인 조사는 다시 조회한다", async () => {
  await withAuditServer(async (target) => {
    const page = await open(target, "home-research-refresh", "fake");
    try {
      await activate(page, "holdings");
      const holdings = report(page, "holdings");
      const failed = holdings.getByText("이번 조사 결과를 불러오지 못했어요.");
      await expect(failed).toBeVisible();
      await evidence(holdings).press("Enter");
      await expect(holdings.getByText("예시전자 분기보고서")).toBeVisible();

      await activate(page, "candidates");
      const candidates = report(page, "candidates");
      await expect(
        candidates.getByText("아직 조사 결과가 없어요."),
      ).toBeVisible();

      await activate(page, "economy");
      const economy = report(page, "economy");
      const updating = page.locator('[data-dock-loading="economy"]');
      await expect(economy.getByText("새 자료를 확인하고 있어요.")).toHaveCount(
        0,
      );
      await expect(updating).toBeVisible();
      await evidence(economy).press("Enter");
      await page.clock.fastForward(5100);
      await expect(updating).toHaveCount(0);
      await expect(economy.getByText("산업 동향 조사")).toBeVisible();
      await page.clock.fastForward(300_100);
      await activate(page, "candidates");
      await expect(
        candidates.getByText("012345", { exact: true }),
      ).toBeVisible();
      await expect(
        candidates.getByRole("button", { name: "종목 상세" }),
      ).toHaveCount(0);
      await activate(page, "holdings");
      await expect(failed).toHaveCount(0);
    } finally {
      await page.close();
    }
  });
});

const planResearch = (page) =>
  page.evaluate(() => {
    const ipc = globalThis.__TAURI_INTERNALS__;
    const invoke = ipc.invoke.bind(ipc);
    globalThis.researchPlan = [];
    ipc.invoke = async (command, ...args) => {
      const value = await invoke(command, ...args);
      if (command !== "get_dashboard_research") return value;
      const step = globalThis.researchPlan.shift();
      if (step === undefined) return value;
      if (step.hold === "yes")
        await new Promise((resolve) => {
          globalThis.releaseResearch = resolve;
        });
      return {
        ...value,
        candidates: { ...value.candidates, ...step.candidates },
      };
    };
  });

const queueResearch = (page, steps) =>
  page.evaluate((next) => {
    globalThis.researchPlan.push(...next);
  }, steps);

const progressSteps = (asOf) => [
  {
    hold: "yes",
    candidates: {
      status: "refreshing",
      progress: { completed: "3", total: "8" },
    },
  },
  {
    hold: "no",
    candidates: {
      status: "refreshing",
      progress: { completed: "128", total: "1024" },
    },
  },
  { hold: "no", candidates: { asOf } },
];

const rect = (locator) =>
  locator.evaluateAll((nodes) =>
    nodes.map((node) => {
      const { x, y, width, height } = node.getBoundingClientRect();
      return [x, y, width, height];
    }),
  );

const tabbarGeometry = (page, scope, points) => async () => ({
  slot: await rect(scope.locator('[data-dock-slot="candidates"]')),
  tabs: await scope.locator(".flexlayout__tab_button").evaluateAll((tabs) =>
    tabs.map((tab) => {
      const { x, width } = tab.getBoundingClientRect();
      return [
        tab.textContent,
        x,
        width,
        globalThis.getComputedStyle(tab).visibility,
      ];
    }),
  ),
  overflow: await scope
    .locator(".flexlayout__tab_button_overflow")
    .evaluateAll((nodes) => nodes.map((node) => node.textContent)),
  controls: await rect(scope.locator('button[data-layout-path*="/button/"]')),
  top: await Promise.all(
    points.map((point) =>
      point.evaluate((el) => el.getBoundingClientRect().top),
    ),
  ),
});

const candidatePoints = (page, body) => [
  ...["시장별 비교 보기", "주목할 새 후보"].map((name) =>
    body.getByText(name, { exact: true }),
  ),
  body
    .locator("table")
    .filter({
      has: page.getByText("새 후보 정량 비교 (100점 만점)", { exact: true }),
    })
    .locator("thead"),
];

const candidateStamp = (page, body) =>
  page
    .locator('[data-dock-slot="candidates"] [data-dock-idle]')
    .or(body.locator("[data-ui-card-header]").filter({ hasText: "분석 기준" }));

const spinMotion = async (page, badge) => {
  const initial = await page.evaluate(() =>
    globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches
      ? "reduce"
      : "no-preference",
  );
  const spinner = badge.locator("svg").locator("xpath=..");
  const motion = async (reducedMotion) => {
    await page.emulateMedia({ reducedMotion });
    return spinner.evaluate((el) => {
      const style = globalThis.getComputedStyle(el);
      return [style.animationName, style.animationIterationCount];
    });
  };
  assert.deepEqual(await motion("no-preference"), ["spin", "infinite"]);
  assert.equal((await motion("reduce"))[0], "none");
  await page.emulateMedia({ reducedMotion: initial });
};

const tabTo = async (page, badge) => {
  await badge.evaluate((target) => {
    const focusable = [
      ...globalThis.document.querySelectorAll(
        "button, [href], input, select, textarea, [tabindex]",
      ),
    ].filter(
      (el) =>
        el !== target &&
        el.tabIndex >= 0 &&
        el.compareDocumentPosition(target) &
          globalThis.Node.DOCUMENT_POSITION_FOLLOWING,
    );
    focusable.at(-1)?.focus({ preventScroll: true });
  });
  await page.keyboard.press("Tab");
  assert.ok(
    await badge.evaluate((el) => el === globalThis.document.activeElement),
  );
};

const showsStatus = async (page, badge, room, label, progress) => {
  const text = badge.locator("[data-truncate]");
  if (room === "label") {
    await expect(text).toHaveText(label);
    await expect(text).toBeVisible();
    if (progress === undefined) return;
    const count = badge.getByText(progress, { exact: true });
    await expect(count).toBeVisible();
    const words = await text.boundingBox();
    const after = await count.boundingBox();
    const slot = await badge.boundingBox();
    assert.ok(after.x - (words.x + words.width) <= 8);
    assert.ok(after.x + after.width < slot.x + slot.width - 16);
    return;
  }
  await expect(text).toBeHidden();
  const tip = progress === undefined ? label : `${label} ${progress}`;
  await expect(badge).not.toHaveAttribute("title", /./u);
  await expect(badge).toHaveAttribute("tabindex", "0");
  await badge.hover();
  await page.clock.runFor(1000);
  await expect(page.getByRole("tooltip")).toHaveText(tip);
  await page.mouse.move(0, 0);
  await page.clock.runFor(1000);
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await tabTo(page, badge);
  await page.clock.runFor(1000);
  await expect(page.getByRole("tooltip")).toHaveText(tip);
  await page.keyboard.press("Escape");
  await page.clock.runFor(1000);
  await expect(page.getByRole("tooltip")).toHaveCount(0);
};

const walkProgress = async (
  page,
  scope,
  geometry,
  badge,
  toolbar = "flexlayout",
  stamp = undefined,
) => {
  const before = await geometry();
  assert.equal(before.slot.length, 1);
  assert.ok(before.slot[0][2] > 0);
  await expect(badge).toHaveCount(0);
  await expect(
    scope.locator('[data-dock-slot="candidates"] [tabindex]'),
  ).toHaveCount(0);
  await queueResearch(page, progressSteps("2026-12-10T09:35:00+09:00"));
  await page.clock.fastForward(300100);
  const room = await scope
    .locator('[data-dock-slot="candidates"]')
    .getAttribute("data-dock-slot-room");
  const stamped = await scope
    .locator('[data-dock-slot="candidates"]')
    .getAttribute("data-dock-slot-stamp");
  const mode = stamped === null ? room : "compact";
  const stampStays = async () => {
    if (stamp === undefined) return;
    await expect(stamp).toBeVisible();
    await expect(stamp).toContainText(/분석 기준/u);
    await expect(stamp).toContainText(/\d{2}:\d{2}/u);
  };
  await expect(badge).toHaveAccessibleName("새 종목 후보 후보 확인 중");
  await showsStatus(page, badge, mode, "후보 확인 중");
  await stampStays();
  const fetching = await geometry();
  assert.deepEqual(fetching.slot, before.slot);
  assert.deepEqual(fetching, before);
  await spinMotion(page, badge);
  assert.deepEqual(await geometry(), before);
  await page.evaluate(() => globalThis.releaseResearch());
  await expect(badge).toHaveAccessibleName("새 종목 후보 재무 보충 3/8");
  await showsStatus(page, badge, mode, "재무 보충", "3/8");
  await stampStays();
  assert.deepEqual(await geometry(), before);
  await page.clock.fastForward(5100);
  await expect(badge).toHaveAccessibleName("새 종목 후보 재무 보충 128/1024");
  assert.deepEqual(await geometry(), before);
  const right = await badge.evaluate((el) => el.getBoundingClientRect().right);
  const trailing = await rect(
    scope.locator('[data-dock-slot="candidates"] ~ button[data-layout-path]'),
  );
  const shown = trailing.filter(([, , width]) => width > 0);
  if (toolbar !== "border") {
    assert.equal(shown.length > 0, toolbar === "flexlayout");
    for (const [x] of shown) assert.ok(right <= x);
  }
  if (mode !== "label") await expect(badge).toBeFocused();
  await page.clock.fastForward(5100);
  await expect(badge).toHaveCount(0);
  await expect(
    scope.locator('[data-dock-slot="candidates"] [tabindex]'),
  ).toHaveCount(0);
  if (mode !== "label")
    assert.equal(
      await scope.evaluate(
        (node) =>
          node.contains(globalThis.document.activeElement) &&
          (globalThis.document.activeElement?.tagName === "BUTTON" ||
            globalThis.document.activeElement?.getAttribute("role") === "tab"),
      ),
      true,
    );
  assert.deepEqual(await geometry(), before);
  return room;
};

test("새 후보 조회·조사 진행 중에도 고정 슬롯 폭과 탭·우측 버튼·본문은 0px 이동한다", async () => {
  await withAuditServer(async (target) => {
    for (const viewport of [sizes.minimum, { width: 1280, height: 700 }]) {
      const page = await target.browser.newPage({ viewport });
      page.setDefaultTimeout(5000);
      await page.clock.install();
      try {
        await page.goto(target.url + "?s=home-research-stress");
        await page.waitForFunction(() => globalThis.auditState === "ready");
        await activate(page, "candidates");
        const body = report(page, "candidates");
        const bar = page
          .locator(".flexlayout__tabset_tabbar_outer")
          .filter({ has: page.locator('[data-dock-slot="candidates"]') });
        const badge = bar.locator('[data-dock-loading="candidates"]');
        await expect(candidatePoints(page, body)[2]).toBeAttached();
        const framed =
          (await bar
            .locator('[data-dock-slot="candidates"]')
            .getAttribute("data-dock-slot-room")) === "label";
        const points = framed
          ? candidatePoints(page, body)
          : [
              body.locator("[data-ui-card-header]").first(),
              ...candidatePoints(page, body),
            ];
        const geometry = tabbarGeometry(page, bar, points);
        const headerStamp = bar.locator(
          '[data-dock-slot="candidates"] [data-dock-idle]',
        );
        const bodyStamp = body.getByText("분석 기준", { exact: true });
        await expect(headerStamp).toHaveCount(framed ? 1 : 0);
        await expect(bodyStamp).toHaveCount(framed ? 0 : 1);
        const stamp = framed
          ? headerStamp
          : body.locator("[data-ui-card-header]").first();
        const previousStamp = await stamp.innerText();
        assert.deepEqual((await geometry()).overflow, []);
        await planResearch(page);
        assert.equal(
          await walkProgress(
            page,
            bar,
            geometry,
            badge,
            "flexlayout",
            candidateStamp(page, body),
          ),
          viewport.width === 1280 ? "compact" : "label",
        );
        await expect(body).toHaveAttribute("data-widget-loading", "idle");
        await expect(stamp).not.toHaveText(previousStamp);
        await activate(page, "holdings");
        await expect(badge).toHaveCount(0);
        await activate(page, "candidates");
      } finally {
        await page.close();
      }
    }
  });
});

test("최대화·독립 프레임·정적 배치에서도 로딩 슬롯은 같은 폭을 유지해 0px 이동한다", async () => {
  await withAuditServer(async (target) => {
    const page = await open(target, "home-research-stress", "fake");
    try {
      await activate(page, "candidates");
      const body = report(page, "candidates");
      const points = candidatePoints(page, body);
      await planResearch(page);
      const docked = page
        .locator(".flexlayout__tabset_tabbar_outer")
        .filter({ has: page.locator('[data-dock-slot="candidates"]') });
      await docked.locator('button[data-layout-path$="/button/max"]').click();
      await expect(
        page.locator(
          ".flexlayout__tabset-maximized, .flexlayout__tabset_maximized",
        ),
      ).toHaveCount(1);
      await walkProgress(
        page,
        docked,
        tabbarGeometry(page, docked, points),
        docked.locator('[data-dock-loading="candidates"]'),
        "flexlayout",
        candidateStamp(page, body),
      );
      await docked.locator('button[data-layout-path$="/button/max"]').click();
      await tab(page, "candidates").click({ button: "right" });
      await page.getByText("독립 프레임으로 띄우기", { exact: true }).click();
      const floating = page.locator(".flexlayout__float_window").filter({
        has: page.locator('[data-dock-slot="candidates"]'),
      });
      await expect(floating).toHaveCount(1);
      await walkProgress(
        page,
        floating,
        tabbarGeometry(page, floating, candidatePoints(page, floating)),
        floating.locator('[data-dock-loading="candidates"]'),
        "floating",
        candidateStamp(page, report(page, "candidates")),
      );
    } finally {
      await page.close();
    }
    const fallback = await target.browser.newPage({ viewport: sizes.minimum });
    fallback.setDefaultTimeout(5000);
    await fallback.clock.install();
    await fallback.addInitScript(() => {
      delete globalThis.ResizeObserver;
    });
    try {
      await fallback.goto(target.url + "?s=home-research-stress");
      await fallback.waitForFunction(() => globalThis.auditState !== undefined);
      assert.equal(
        await fallback.evaluate(() => globalThis.auditState),
        "ready",
      );
      const section = fallback.locator('section[data-tab-id="candidates"]');
      await expect(section).toHaveCount(1);
      await expect(fallback.locator(".flexlayout__tab_button")).toHaveCount(0);
      const body = report(fallback, "candidates");
      const points = candidatePoints(fallback, body);
      await expect(points[2]).toBeAttached();
      await planResearch(fallback);
      const geometry = async () => ({
        ...(await tabbarGeometry(fallback, section, points)()),
        remove: await rect(section.getByRole("button", { name: "위젯 제거" })),
      });
      await walkProgress(
        fallback,
        section,
        geometry,
        section.locator('[data-dock-loading="candidates"]'),
        "static",
        candidateStamp(fallback, body),
      );
    } finally {
      await fallback.close();
    }
  });
});

test("넓은·좁은 슬롯 경계를 소수 폭으로 오가도 판정은 한 번씩만 바뀌고 넘침 버튼이 생기지 않는다", async () => {
  await withAuditServer(async (target) => {
    const page = await target.browser.newPage({
      viewport: { width: 1429, height: 700 },
    });
    page.setDefaultTimeout(5000);
    try {
      await page.goto(target.url + "?s=home-ready");
      await page.waitForFunction(() => globalThis.auditState === "ready");
      const slot = page.locator('[data-dock-slot="holdings"]');
      await expect(slot).toHaveAttribute("data-dock-slot-room", "label");
      await page.evaluate(() => {
        globalThis.roomFlips = 0;
        new globalThis.MutationObserver((records) => {
          globalThis.roomFlips += records.length;
        }).observe(globalThis.document.body, {
          subtree: true,
          attributes: true,
          attributeFilter: ["data-dock-slot-room"],
        });
      });
      const flips = () => page.evaluate(() => globalThis.roomFlips);
      const quarters = Array.from({ length: 41 }, (_, step) => 1428 - step / 4);
      const seen = [];
      for (const width of [...quarters, ...quarters.toReversed()]) {
        await page.evaluate((pad) => {
          globalThis.document.body.style.paddingRight = `${pad}px`;
        }, 1429 - width);
        const before = await flips();
        await page.evaluate(
          () =>
            new Promise((resolve) => {
              globalThis.requestAnimationFrame(() =>
                globalThis.requestAnimationFrame(() =>
                  globalThis.requestAnimationFrame(resolve),
                ),
              );
            }),
        );
        assert.ok((await flips()) - before <= 1, String(width));
        assert.equal(
          await page.locator(".flexlayout__tab_button_overflow").count(),
          0,
          String(width),
        );
        const room = await slot.getAttribute("data-dock-slot-room");
        if (seen.at(-1) !== room) seen.push(room);
      }
      assert.deepEqual(seen, ["label", "compact", "label"]);
      assert.equal(await flips(), 2);
    } finally {
      await page.close();
    }
  });
});

test("조회 중 창 폭이 바뀌어 넓은·좁은 슬롯이 바뀌어도 표시의 키보드 초점은 본문으로 빠지지 않고 끝나면 툴바 버튼으로 간다", async () => {
  await withAuditServer(async (target) => {
    const page = await target.browser.newPage({
      viewport: { width: 1280, height: 700 },
    });
    page.setDefaultTimeout(5000);
    await page.clock.install();
    try {
      await page.goto(target.url + "?s=home-research-stress");
      await page.waitForFunction(() => globalThis.auditState === "ready");
      await activate(page, "candidates");
      const bar = page
        .locator(".flexlayout__tabset_tabbar_outer")
        .filter({ has: page.locator('[data-dock-slot="candidates"]') });
      const slot = bar.locator('[data-dock-slot="candidates"]');
      const badge = bar.locator('[data-dock-loading="candidates"]');
      const resize = async (width, room) => {
        await page.setViewportSize({ width, height: 700 });
        await expect(slot).toHaveAttribute("data-dock-slot-room", room);
      };
      await planResearch(page);
      await queueResearch(page, progressSteps("2026-12-10T09:35:00+09:00"));
      await page.clock.fastForward(300100);
      await expect(badge).toHaveAccessibleName("새 종목 후보 후보 확인 중");
      await resize(1440, "label");
      await resize(1280, "compact");
      await tabTo(page, badge);
      await resize(1440, "label");
      await expect(badge).toBeFocused();
      await resize(1280, "compact");
      await expect(badge).toBeFocused();
      await page.evaluate(() => globalThis.releaseResearch());
      await expect(badge).toHaveAccessibleName("새 종목 후보 재무 보충 3/8");
      await expect(badge).toBeFocused();
      await page.clock.fastForward(5100);
      await page.clock.fastForward(5100);
      await expect(badge).toHaveCount(0);
      assert.equal(
        await bar.evaluate(
          (node) =>
            node.contains(globalThis.document.activeElement) &&
            globalThis.document.activeElement?.tagName === "BUTTON",
        ),
        true,
      );
    } finally {
      await page.close();
    }
  });
});

const dragToBorder = async (page, edge) => {
  const tab = await page
    .getByRole("tab", { name: tabs.candidates, exact: true })
    .boundingBox();
  const ws = await page.locator("[data-dock-workspace]").boundingBox();
  const from = [tab.x + tab.width / 2, tab.y + tab.height / 2];
  const to = {
    left: [ws.x + 3, ws.y + 120],
    right: [ws.x + ws.width - 3, ws.y + 120],
    bottom: [ws.x + 120, ws.y + ws.height - 3],
  }[edge];
  await page.mouse.move(...from);
  await page.mouse.down();
  for (let step = 1; step <= 20; step += 1)
    await page.mouse.move(
      from[0] + ((to[0] - from[0]) * step) / 20,
      from[1] + ((to[1] - from[1]) * step) / 20,
    );
  const strip = page.locator(`.flexlayout__border_${edge}`);
  await expect(strip).toBeVisible();
  const box = await strip.boundingBox();
  await page.mouse.move(
    box.x + box.width / 2,
    box.y + Math.min(box.height / 2, 40),
    { steps: 5 },
  );
  await page.mouse.up();
  return strip;
};

const borderGeometry = (strip, points) => async () => ({
  slot: await rect(strip.locator('[data-dock-slot="candidates"]')),
  bar: await rect(strip),
  buttons: await rect(
    strip.locator(
      ".flexlayout__border_button, .flexlayout__border_toolbar_button",
    ),
  ),
  top: await Promise.all(
    points.map((point) =>
      point.evaluate((el) => el.getBoundingClientRect().top),
    ),
  ),
});

test("왼쪽·오른쪽·아래 보더로 옮긴 탭은 스피너만 담는 좁은 슬롯을 쓰고 보더 바 두께와 위치가 그대로다", async () => {
  await withAuditServer(async (target) => {
    for (const edge of ["left", "right", "bottom"]) {
      const page = await target.browser.newPage({ viewport: sizes.minimum });
      page.setDefaultTimeout(5000);
      await page.clock.install();
      try {
        await page.goto(target.url + "?s=home-research-stress");
        await page.waitForFunction(() => globalThis.auditState === "ready");
        const strip = await dragToBorder(page, edge);
        const slot = strip.locator('[data-dock-slot="candidates"]');
        await expect(slot).toHaveAttribute("data-dock-slot-room", "icon");
        const body = report(page, "candidates");
        const points = candidatePoints(page, body);
        await expect(points[2]).toBeAttached();
        const badge = strip.locator('[data-dock-loading="candidates"]');
        const geometry = borderGeometry(strip, points);
        const open = await geometry();
        const thickness = ([[, , width, height]]) =>
          edge === "bottom" ? height : width;
        const [[, , slotWidth, slotHeight]] = open.slot;
        assert.ok(slotWidth <= thickness(open.bar));
        assert.ok(slotHeight <= thickness(open.bar));
        await planResearch(page);
        assert.equal(
          await walkProgress(
            page,
            strip,
            geometry,
            badge,
            "border",
            candidateStamp(page, body),
          ),
          "icon",
        );
        await strip
          .locator(".flexlayout__border_button")
          .filter({ hasText: tabs.candidates })
          .click();
        await expect(slot).toHaveCount(0);
        assert.equal(thickness(await rect(strip)), thickness(open.bar));
      } finally {
        await page.close();
      }
    }
  });
});

const tabVisibility = (page) =>
  page.locator(".flexlayout__tabset_tabbar_outer").evaluateAll((bars) =>
    bars.map((bar) => {
      const strip = bar
        .querySelector(".flexlayout__tabset_tabbar_inner")
        .getBoundingClientRect();
      return {
        tabs: [...bar.querySelectorAll(".flexlayout__tab_button")].map(
          (tab) => {
            const { left, right } = tab.getBoundingClientRect();
            return [
              tab.textContent,
              left >= strip.left - 1 && right <= strip.right + 1
                ? "whole"
                : "cut",
            ];
          },
        ),
        overflow: [
          ...bar.querySelectorAll(".flexlayout__tab_button_overflow"),
        ].map((node) => node.textContent),
      };
    }),
  );

test("쉬는 탭바의 탭 제목은 로딩 슬롯이 없을 때만큼 보이고 여유가 없으면 스피너만 남긴다", async () => {
  await withAuditServer(async (target) => {
    for (const viewport of [sizes.minimum, { width: 1280, height: 700 }]) {
      const page = await target.browser.newPage({ viewport });
      page.setDefaultTimeout(5000);
      try {
        await page.goto(target.url + "?s=home-ready");
        await page.waitForFunction(() => globalThis.auditState === "ready");
        const slots = page.locator("[data-dock-slot]");
        await expect(slots.first()).toBeAttached();
        await page.waitForTimeout(300);
        const shown = await tabVisibility(page);
        const rooms = await slots.evaluateAll((nodes) =>
          nodes.map((node) => [
            node.getAttribute("data-dock-slot"),
            node.getAttribute("data-dock-slot-room"),
          ]),
        );
        assert.ok(shown.length > 1);
        for (const bar of shown) {
          assert.deepEqual(bar.overflow, []);
          for (const [, state] of bar.tabs) assert.equal(state, "whole");
        }
        assert.ok(
          rooms.every(([, room]) => room === "label" || room === "compact"),
        );
        if (viewport.width === 1280)
          assert.ok(rooms.some(([, room]) => room === "compact"));
        await page.evaluate(() => {
          globalThis.document
            .querySelectorAll("[data-dock-slot]")
            .forEach((node) => {
              node.remove();
            });
        });
        await page.waitForTimeout(300);
        assert.deepEqual(await tabVisibility(page), shown);
      } finally {
        await page.close();
      }
    }
  });
});

const steerBriefingJobs = (page) =>
  page.evaluate(() => {
    const ipc = globalThis.__TAURI_INTERNALS__;
    const invoke = ipc.invoke.bind(ipc);
    globalThis.briefingJob = "idle";
    ipc.invoke = async (command, args, ...rest) => {
      if (
        command === "get_briefings" &&
        args?.request?.scope === "weekly-review"
      )
        return { weekly_review: null };
      const value = await invoke(command, args, ...rest);
      const running = globalThis.briefingJob === "running";
      if (command === "get_job_activity")
        return {
          ...value,
          jobs: value.jobs.map((job) => ({
            ...job,
            activity:
              job.job === "estimates" ||
              (running && job.job === "morning-briefing")
                ? "running"
                : "idle",
          })),
        };
      if (command === "get_data_status" && args?.request?.scope === "telemetry")
        return {
          ...value,
          telemetry: {
            server_now: "2026-12-10T09:00:00+09:00",
            market_link: "market-closed",
            kr_market: "closed",
            us_market: "closed",
            active_tasks:
              running || globalThis.briefingJob === "weekly"
                ? [{ kind: "briefing", detail: "주간 점검" }]
                : [],
            channels: [],
          },
        };
      return value;
    };
  });

const briefingCards = (page) =>
  page
    .locator(
      '[data-widget-frame="briefing"] :is([data-widget-card], [data-ui-card])',
    )
    .evaluateAll((cards) =>
      cards.map((card) => {
        const box = card.getBoundingClientRect();
        const header = card.querySelector("[data-ui-card-header]");
        return [
          card.querySelector("h3")?.textContent ?? "",
          Math.round(box.top),
          Math.round(header.getBoundingClientRect().height),
          Math.round(header.nextElementSibling.getBoundingClientRect().top),
        ];
      }),
    );

const openBriefingLayout = async (target, layout) => {
  const page = await target.browser.newPage({ viewport: sizes.minimum });
  page.setDefaultTimeout(5000);
  await page.clock.install();
  if (layout === "static")
    await page.addInitScript(() => {
      delete globalThis.ResizeObserver;
    });
  await page.goto(target.url + "?s=home-empty");
  await page.waitForFunction(() => globalThis.auditState === "ready");
  await steerBriefingJobs(page);
  if (layout === "docked") await activate(page, "briefing");
  else await expect(page.locator(".flexlayout__tab_button")).toHaveCount(0);
  return page;
};

test("브리핑·주간 점검 빈 카드는 도킹·정적 배치에서 작업 시작·종료 때 머리줄에 만드는 중 표시 없이 높이와 본문 위치가 그대로다", async () => {
  await withAuditServer(async (target) => {
    for (const layout of ["docked", "static"]) {
      const page = await openBriefingLayout(target, layout);
      try {
        const frame = page.locator('[data-widget-frame="briefing"]');
        const badge = page.locator('[data-dock-loading="briefing"]');
        const headers = frame.locator("[data-ui-card-header]");
        const settle = async (job) => {
          await page.evaluate((next) => {
            globalThis.briefingJob = next;
          }, job);
          await page.clock.fastForward(65000);
        };
        await settle("idle");
        await expect(frame).toContainText("아직 주간 점검 결과가 없어요");
        await expect(badge).toHaveCount(0);
        const idle = await briefingCards(page);
        assert.ok(idle.length >= 3, JSON.stringify(idle));
        for (const [job, label] of [
          ["running", "새 브리핑 만드는 중"],
          ["weekly", "주간 점검 중"],
        ]) {
          await settle(job);
          await expect(badge).toHaveAccessibleName(
            new RegExp("오늘 브리핑 " + label, "u"),
          );
          await expect(headers.filter({ hasText: "만드는 중" })).toHaveCount(0);
          assert.deepEqual(await briefingCards(page), idle);
        }
        await settle("idle");
        await expect(badge).toHaveCount(0);
        assert.deepEqual(await briefingCards(page), idle);
      } finally {
        await page.close();
      }
    }
  });
});

test("총평가 탭바 로딩은 기간 수익률 계산 중에는 계속 켜지고 계산 대기 중의 폴링에는 켜지지 않는다", async () => {
  await withAuditServer(async (target) => {
    const page = await open(target, "home-ready", "fake");
    try {
      await page.evaluate(() => {
        const ipc = globalThis.__TAURI_INTERNALS__;
        const invoke = ipc.invoke.bind(ipc);
        globalThis.performanceStatus = "ready";
        globalThis.performanceHold = "no";
        ipc.invoke = async (command, args, ...rest) => {
          const value = await invoke(command, args, ...rest);
          if (command !== "get_performance") return value;
          globalThis.performanceCalls = (globalThis.performanceCalls ?? 0) + 1;
          if (globalThis.performanceHold === "yes")
            await new Promise((resolve) => {
              globalThis.releasePerformance = resolve;
            });
          return {
            ...value,
            lines: value.lines.map((line, index) =>
              index === 2
                ? { ...line, status: globalThis.performanceStatus }
                : line,
            ),
          };
        };
      });
      const slot = page.locator('[data-dock-slot="overview"]');
      const badge = slot.locator('[data-dock-loading="overview"]');
      const calls = () => page.evaluate(() => globalThis.performanceCalls ?? 0);
      const answer = async (status, hold, wait) => {
        await page.evaluate(
          ([next, held]) => {
            globalThis.performanceStatus = next;
            globalThis.performanceHold = held;
          },
          [status, hold],
        );
        const before = await calls();
        await page.clock.fastForward(wait);
        await expect.poll(calls).toBeGreaterThan(before);
      };
      const release = () =>
        page.evaluate(() => globalThis.releasePerformance());
      await expect(slot).toBeAttached();
      await expect(badge).toHaveCount(0);
      await answer("calculating", "no", 600_000);
      await expect(badge).toHaveAccessibleName(/총평가 수익률 계산 중/u);
      await page.clock.fastForward(1_000);
      await expect(badge).toHaveAccessibleName(/총평가 수익률 계산 중/u);
      await answer("waiting", "yes", 2_000);
      await release();
      await expect(badge).toHaveCount(0);
      await page.clock.fastForward(5_000);
      await expect(badge).toHaveCount(0);
      await answer("waiting", "yes", 5_000);
      await page.clock.runFor(500);
      await expect(badge).toHaveCount(0);
      await release();
      await expect(badge).toHaveCount(0);
      await answer("ready", "no", 10_000);
      await expect(badge).toHaveCount(0);
    } finally {
      await page.close();
    }
  });
});

test("운영 해시 라우터에서 조사 이동·설정 왕복·새로고침이 현재 경로를 유지한다", async () => {
  await withAuditServer(async (target) => {
    const page = await open(target, "home-ready&hash-route#/");
    try {
      await activate(page, "candidates");
      assert.equal(new URL(page.url()).hash, "#/");
      await page
        .getByRole("button", { name: "설정", exact: true })
        .press("Enter");
      await expect(page).toHaveURL(/#\/settings$/u);
      await page.goBack();
      await expect(tab(page, "candidates")).toBeVisible();
      assert.equal(new URL(page.url()).hash, "#/");
      await page.reload();
      await expect(tab(page, "candidates")).toBeVisible();
      assert.equal(new URL(page.url()).hash, "#/");

      await activate(page, "candidates");
      const details = report(page, "candidates").getByRole("button", {
        name: "종목 상세",
      });
      await details.press("Enter");
      const close = page.getByRole("button", { name: "닫기", exact: true });
      await expect(close).toBeVisible();
      const quote = page.locator("[data-ui-card]").filter({
        has: page.getByRole("heading", { name: "시세", exact: true }),
      });
      await expect(quote.getByText("예시전력", { exact: true })).toBeVisible();
      await expect(quote.getByText("012345", { exact: true })).toBeVisible();
      await close.press("Enter");
      await expect(details).toBeVisible();
      await activate(page, "positions");
      await page
        .getByRole("button", { name: "예시전자", exact: true })
        .press("Enter");
      await expect(close).toBeVisible();
      await expect(quote.getByText("예시전자", { exact: true })).toBeVisible();
      await expect(quote.getByText("005930", { exact: true })).toBeVisible();
      await close.press("Enter");
      await activate(page, "allocation");
      const allocationTables = page.locator(
        '[data-widget-frame="allocation"] table',
      );
      await expect(allocationTables).toHaveCount(2);
      await expect(allocationTables.nth(0)).toBeVisible();
      await expect(allocationTables.nth(1)).toBeVisible();
      const allocationBounds = await page.evaluate(() => {
        const panel = globalThis.document.querySelector(
          '[data-widget-frame="allocation"]',
        );
        const tables = [...panel.querySelectorAll("table")];
        const surfaces = [...panel.querySelectorAll("[data-widget-table]")];
        return {
          tables: tables.map((table) => {
            const rect = table.getBoundingClientRect();
            return { top: rect.top, bottom: rect.bottom, height: rect.height };
          }),
          surfaces: surfaces.map((surface) => {
            const rect = surface.getBoundingClientRect();
            return { top: rect.top, bottom: rect.bottom, height: rect.height };
          }),
        };
      });
      assert.equal(allocationBounds.tables.length, 2);
      assert.equal(allocationBounds.surfaces.length, 2);
      assert.ok(
        allocationBounds.tables[0].bottom <=
          allocationBounds.tables[1].top + 0.5,
        JSON.stringify(allocationBounds),
      );
      assert.ok(
        allocationBounds.surfaces[0].bottom <=
          allocationBounds.surfaces[1].top + 0.5,
        JSON.stringify(allocationBounds),
      );
    } finally {
      await page.close();
    }
  });
});

const tableWidgetEntry = join(
  desktopRoot,
  "dashboard-table-widget-fixture.tsx",
);
const tableWidgetFixture = `
import React from "react";
import { createRoot } from "react-dom/client";
import { QueryClientProvider } from "@tanstack/react-query";
import { createAppQueryClient } from "./src/app/query";
import { AllocationSection } from "./src/features/portfolio/ui/AllocationSection";
import { BriefingCard } from "./src/features/briefing";
import { ContextScope } from "./src/features/chat";
import { ImportantDisclosureCards } from "./src/features/disclosures";
import { HoldingsCard } from "./src/features/portfolio/ui/HoldingsCard";
import { ScorecardPanel } from "./src/features/scorecard";
import { SignalCards } from "./src/features/signal";
import { WeeklyReviewCard } from "./src/features/weekly-review";
import { ScrollArea } from "./src/shared/ds/ScrollArea";
import { WidgetFrame } from "./src/shared/ds/WidgetFrame";
import {
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parseMoney,
  parsePercentDisplay,
  parseQuantity,
  parseTicker,
  parseTimestamp,
} from "./src/shared/lib";
import "./src/shared/ds/theme.css";

const must = (result) => {
  if (result.kind !== "ok") throw new Error("fixture value rejected");
  return result.value;
};
const id = (v) => must(parseEntityId(v));
const dec = (v) => must(parseChartDecimal(v));
const free = (v) => must(parseFreeText(v));
const krw = (v) => must(parseMoney(v, "KRW"));
const pct = (v) => must(parsePercentDisplay(v));
const qty = (v) => must(parseQuantity(v));
const ticker = (v) => must(parseTicker(v));
const ts = (v) => must(parseTimestamp(v));

const longBriefingMarkdown = [
  "## 오늘 시장 핵심 요약",
  "",
  "### 보유 종목 점검",
  "",
  "**NAVER (035420)** — 광고와 커머스 부문의 수익성 개선 흐름이 이어지는 가운데 검색 개편 이후 체류 시간과 클릭률 변화, AI 브리핑 서비스 도입에 따른 비용 구조를 함께 점검해야 합니다. 단기 등락보다 분기 영업이익률과 현금흐름 추이를 기준으로 대응합니다.",
  "",
  "**KB금융 (105560)** — 금리 인하 기대와 주주환원 확대 정책이 동시에 작용하고 있습니다. 보통주자본비율(CET1) 유지 여부와 분기 배당·자사주 소각 실행 속도를 우선 확인합니다.",
  "",
  "**삼성전자 (005930)** — 메모리 업황 회복과 고대역폭메모리(HBM) 납품 일정, 파운드리 가동률 추이를 함께 살펴야 합니다. 환율 변동과 글로벌 반도체 수요 지표를 같이 점검합니다.",
  "",
  "- 장 시작 전 원·달러 환율과 미국 국채 금리 변화를 확인합니다.",
  "- 주요 공시와 실적 가이던스 변경 여부를 확인한 뒤 비중을 점검합니다.",
  "- 장중 변동성이 확대되더라도 미리 정한 손절선과 현금 비중 원칙을 지킵니다.",
].join("\\n");

const briefingsView = {
  latest: {
    id: id("morning-2026-12-09"),
    kind: "morning",
    finishedAt: ts("2026-12-09T08:15:00+09:00"),
    outcome: {
      kind: "completed",
      body: free(longBriefingMarkdown),
      sources: [],
    },
  },
  past: [],
};

const disclosuresView = {
  checkedAt: ts("2026-12-09T08:20:00+09:00"),
  cards: [
    {
      id: id("disc-1"),
      url: undefined,
      symbol: id("035420"),
      name: free("NAVER"),
      title: free("자기주식 취득 신탁계약 체결 결정"),
      level: "high",
      recordedAt: ts("2026-12-09T08:10:00+09:00"),
    },
  ],
};

const weeklyReviewView = {
  status: "ready",
  card: {
    week: free("2026-12-07"),
    findingsStatus: "checked",
    findings: [],
    scorecard: "refreshed",
    narrativeStatus: "written",
    narrative: free("지난주 보유 종목과 현금 비중이 정해 둔 기준 안에서 안정적으로 유지되었습니다."),
    checkedAt: ts("2026-12-07T07:30:00+09:00"),
  },
};

const idleJobs = {
  load: () => Promise.resolve({ kind: "ok", value: { jobs: [] } }),
  run: () => Promise.resolve({ kind: "ok", value: { job: "morning-briefing", outcome: "accepted" } }),
  cancel: () => Promise.resolve({ kind: "ok", value: { job: "morning-briefing", outcome: "not-waiting" } }),
};

const signalsView = {
  evaluatedAt: ts("2026-12-09T09:10:00+09:00"),
  cards: [
    {
      id: id("sig-1"),
      name: free("NAVER"),
      ticker: ticker("035420"),
      direction: "buy",
      market: "open",
      orderSwitch: "off",
      proposal: undefined,
      price: krw("215000"),
      sizing: { kind: "unavailable", reason: "no-proposal" },
      aiProbability: pct("68.0"),
      trackedProbability: pct("64.5"),
      threshold: pct("60.0"),
      binHitRate: pct("63.2"),
      binCount: dec("19"),
      rationale: free("광고와 커머스 수익성 개선이 확인되었고 최근 실적 가이던스가 상향되었습니다."),
      counterargument: free("단기 거시 변동성과 경쟁 비용 확대 가능성을 함께 점검해야 합니다."),
      sources: [],
    },
  ],
  watchCards: [],
};

const scorecardView = {
  asOf: ts("2026-12-09T09:00:00+09:00"),
  combinations: [
    {
      id: id("comb-1"),
      model: free("model-a"),
      horizon: free("20d"),
      judged: dec("24"),
      verdict: "ready",
      brier: dec("0.21"),
      bins: [],
      signalReturn: pct("4.2"),
      benchmarkReturn: pct("1.8"),
      intervalLow: pct("1.1"),
      intervalHigh: pct("7.3"),
      intervalEdge: "confirmed",
      comparisons: dec("2"),
    },
  ],
};

const signalSources = {
  signals: () => Promise.resolve({ kind: "ok", value: signalsView }),
  requestOrderApproval: () => Promise.resolve({ kind: "ok", value: "other" }),
  skipSignal: () => Promise.resolve({ kind: "ok", value: undefined }),
  skipSignalOccurrence: () => Promise.resolve({ kind: "ok", value: undefined }),
};

const holdings = Array.from({ length: 8 }, (_, index) => {
  const code = String(100000 + index).padStart(6, "0");
  return {
    id: id(code),
    name: free(\`보유종목\${index + 1}\`),
    ticker: ticker(code),
    quantity: qty(String((index + 1) * 10)),
    value: krw(String((index + 1) * 1250000)),
    profit: {
      amount: krw(String((index + 1) * 45000)),
      rate: pct(\`\${(index + 1).toFixed(2)}\`),
      direction: "up",
    },
    trading: "trading",
  };
});

const stops = {
  status: "ready",
  data: {
    rows: holdings.map((row, index) => ({
      id: row.id,
      reading: {
        kind: "ready",
        stop: {
          line: krw(String(60000 + index * 1500)),
          gapRate: pct(\`\${(3.25 + index * 1.11).toFixed(2)}\`),
          standing: index % 2 === 0 ? "holding" : "breached",
        },
      },
    })),
  },
};

const allocationView = {
  concentration: "concentrated",
  sectorRefresh: "idle",
  instruments: Array.from({ length: 5 }, (_, index) => ({
    id: id(\`inst-\${index + 1}\`),
    label: free(\`종목비중\${index + 1}\`),
    value: krw(String((index + 1) * 800000)),
    weight: pct(\`\${(20 - index * 2).toFixed(1)}\`),
    level: index === 0 ? "over-cap" : "normal",
  })),
  sectors: Array.from({ length: 4 }, (_, index) => ({
    id: id(\`sec-\${index + 1}\`),
    label: free(\`섹터비중\${index + 1}\`),
    value: krw(String((index + 1) * 950000)),
    weight: pct(\`\${(25 - index * 3).toFixed(1)}\`),
    level: index === 0 ? "warning" : "normal",
  })),
};

const mode = new URLSearchParams(globalThis.location.search).get("mode");
const renderBody = () => {
  if (mode === "positions") {
    return (
      <ScrollArea direction="both" dockPanel="positions" label={free("보유 종목")}>
        <WidgetFrame panel="positions" title={free("보유 종목")} loading={{phase:"idle",label:free("갱신 중")}}>
          <HoldingsCard
            holdings={holdings}
            stops={stops}
            onOpenInstrument={() => {}}
            onOpenTransactions={() => {}}
          />
        </WidgetFrame>
      </ScrollArea>
    );
  }
  if (mode === "positions-clamped") {
    return (
      <div
        data-clamped-host=""
        style={{ height: "100%", width: "100%", overflowY: "auto", overflowX: "hidden" }}
      >
        <WidgetFrame panel="positions" title={free("보유 종목")} loading={{phase:"idle",label:free("갱신 중")}}>
          <HoldingsCard
            holdings={holdings}
            stops={stops}
            onOpenInstrument={() => {}}
            onOpenTransactions={() => {}}
          />
        </WidgetFrame>
      </div>
    );
  }
  if (mode === "briefing") {
    return (
      <ScrollArea direction="both" dockPanel="briefing" label={free("오늘 브리핑")}>
        <WidgetFrame panel="briefing" title={free("오늘 브리핑")} loading={{phase:"idle",label:free("갱신 중")}}>
          <ContextScope gap="space-4" label={free("오늘 브리핑")} kind="frame">
            <BriefingCard
              presentation="summary"
              load={() => Promise.resolve({ kind: "ok", value: briefingsView })}
              jobs={idleJobs}
              onOpenHistory={() => {}}
            />
            <ImportantDisclosureCards
              load={() => Promise.resolve({ kind: "ok", value: disclosuresView })}
              onOpenInstrument={() => {}}
            />
            <WeeklyReviewCard
              load={() => Promise.resolve({ kind: "ok", value: weeklyReviewView })}
              onOpenInstrument={() => {}}
            />
          </ContextScope>
        </WidgetFrame>
      </ScrollArea>
    );
  }
  if (mode === "briefing-clamped") {
    return (
      <div
        data-clamped-host=""
        style={{ height: "100%", width: "100%", overflowY: "auto", overflowX: "hidden" }}
      >
        <WidgetFrame panel="briefing" title={free("오늘 브리핑")} loading={{phase:"idle",label:free("갱신 중")}}>
          <ContextScope gap="space-4" label={free("오늘 브리핑")} kind="frame">
            <BriefingCard
              presentation="summary"
              load={() => Promise.resolve({ kind: "ok", value: briefingsView })}
              jobs={idleJobs}
              onOpenHistory={() => {}}
            />
            <ImportantDisclosureCards
              load={() => Promise.resolve({ kind: "ok", value: disclosuresView })}
              onOpenInstrument={() => {}}
            />
            <WeeklyReviewCard
              load={() => Promise.resolve({ kind: "ok", value: weeklyReviewView })}
              onOpenInstrument={() => {}}
            />
          </ContextScope>
        </WidgetFrame>
      </div>
    );
  }
  if (mode === "signals") {
    return (
      <ScrollArea direction="both" dockPanel="signals" label={free("신호")}>
        <WidgetFrame panel="signals" title={free("신호")} loading={{phase:"idle",label:free("갱신 중")}}>
          <SignalCards
            sources={signalSources}
            footer={
              <ScorecardPanel
                load={() => Promise.resolve({ kind: "ok", value: scorecardView })}
                ruleLoad={() => Promise.resolve({ kind: "ok", value: { groups: [] } })}
              />
            }
          />
        </WidgetFrame>
      </ScrollArea>
    );
  }
  if (mode === "short-widget") {
    return (
      <ScrollArea direction="both" dockPanel="briefing" label={free("오늘 브리핑")}>
        <WidgetFrame panel="briefing" title={free("오늘 브리핑")} loading={{phase:"idle",label:free("갱신 중")}}>
          <WeeklyReviewCard
            load={() => Promise.resolve({ kind: "ok", value: weeklyReviewView })}
            onOpenInstrument={() => {}}
          />
        </WidgetFrame>
      </ScrollArea>
    );
  }
  return (
    <ScrollArea direction="both" dockPanel="allocation" label={free("자산배분과 쏠림")}>
      <WidgetFrame panel="allocation" title={free("자산배분과 쏠림")} loading={{phase:"idle",label:free("갱신 중")}}>
        <AllocationSection
          view={{status:"ready", data:allocationView}}
          retry={() => {}}
        />
      </WidgetFrame>
    </ScrollArea>
  );
};
createRoot(globalThis.document.querySelector("main")).render(
  <QueryClientProvider client={createAppQueryClient()}>
    <div className="flex flex-col h-full w-full scroll-flex">
      {renderBody()}
    </div>
  </QueryClientProvider>,
);
`;

const bundleTableWidgetFixture = async () => {
  const bundle = await build({
    root: desktopRoot,
    logLevel: "silent",
    plugins: [
      {
        name: "dashboard-table-widget-fixture",
        resolveId: (id) =>
          id === tableWidgetEntry ? tableWidgetEntry : undefined,
        load: (id) =>
          id === tableWidgetEntry ? tableWidgetFixture : undefined,
      },
    ],
    define: { "process.env.NODE_ENV": '"production"' },
    build: {
      write: false,
      lib: {
        entry: tableWidgetEntry,
        name: "DashboardTableWidgetFixture",
        formats: ["iife"],
      },
    },
  });
  return [bundle].flat()[0].output;
};

const mountTableWidget = async (browser, output, mode, viewport) => {
  const page = await browser.newPage({ viewport });
  await page.route(`http://widget.test/?mode=${mode}`, (route) =>
    route.fulfill({
      contentType: "text/html",
      body: '<main style="height:100vh;width:100vw;display:flex;flex-direction:column"></main>',
    }),
  );
  await page.goto(`http://widget.test/?mode=${mode}`);
  await page.addStyleTag({
    content: output.find((item) => item.fileName.endsWith(".css")).source,
  });
  await page.addScriptTag({
    content: output.find((item) => item.type === "chunk").code,
  });
  return page;
};

test("좁은 대시보드 위젯에서 다행 보유 표는 세로 잘림 없이 가로 스크롤로 끝 %까지 보이고 다중 표 위젯은 겹치지 않는다", async () => {
  const output = await bundleTableWidgetFixture();
  const browser = await launchBrowser();
  try {
    const positionsPage = await mountTableWidget(browser, output, "positions", {
      width: 360,
      height: 240,
    });
    try {
      await positionsPage.getByRole("button", { name: "보유종목8" }).waitFor();
      const metrics = await positionsPage.evaluate(() => {
        const dock = globalThis.document.querySelector(
          '[data-dock-content="positions"]',
        );
        const surface = globalThis.document.querySelector(
          "[data-widget-table]",
        );
        const viewport = surface.querySelector("[data-scroll-viewport]");
        const table = viewport.querySelector("table");
        const rows = [...table.querySelectorAll("tbody tr")];
        const lastRow = rows.at(-1);
        const lastStopCell = lastRow.lastElementChild;
        const before = {
          rowCount: rows.length,
          surfaceHeight: surface.getBoundingClientRect().height,
          tableHeight: table.getBoundingClientRect().height,
          viewportClientHeight: viewport.clientHeight,
          viewportScrollHeight: viewport.scrollHeight,
          viewportClientWidth: viewport.clientWidth,
          viewportScrollWidth: viewport.scrollWidth,
          viewportBottom: viewport.getBoundingClientRect().bottom,
          lastRowBottom: lastRow.getBoundingClientRect().bottom,
          dockScrollHeight: dock.scrollHeight,
          dockClientHeight: dock.clientHeight,
          dockScrollWidth: dock.scrollWidth,
          dockClientWidth: dock.clientWidth,
        };
        dock.scrollTop = dock.scrollHeight;
        dock.scrollLeft = dock.scrollWidth;
        viewport.scrollLeft = viewport.scrollWidth;
        const dockRect = dock.getBoundingClientRect();
        const viewportRect = viewport.getBoundingClientRect();
        const lastRowRect = lastRow.getBoundingClientRect();
        const percentSpan = [...lastStopCell.querySelectorAll("span")].find(
          (node) => (node.textContent ?? "").includes("%"),
        );
        const percentRect = percentSpan?.getBoundingClientRect();
        return {
          before,
          after: {
            scrolledX: Math.max(dock.scrollLeft, viewport.scrollLeft),
            viewportBottom: viewportRect.bottom,
            lastRowTop: lastRowRect.top,
            lastRowBottom: lastRowRect.bottom,
            dockTop: dockRect.top,
            dockBottom: dockRect.bottom,
            dockRight: dockRect.right,
            percentText: percentSpan?.textContent ?? "",
            percentRight: percentRect?.right ?? -1,
            percentBottom: percentRect?.bottom ?? -1,
            viewportRight: viewportRect.right,
          },
        };
      });
      assert.equal(metrics.before.rowCount, 8);
      assert.ok(
        metrics.before.surfaceHeight >= metrics.before.tableHeight - 1,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.before.viewportScrollHeight <=
          metrics.before.viewportClientHeight + 1,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.before.viewportBottom >= metrics.before.lastRowBottom - 1,
        JSON.stringify(metrics),
      );
      assert.ok(
        Math.max(
          metrics.before.dockScrollWidth - metrics.before.dockClientWidth,
          metrics.before.viewportScrollWidth -
            metrics.before.viewportClientWidth,
        ) > 0,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.before.dockScrollHeight > metrics.before.dockClientHeight,
        JSON.stringify(metrics),
      );
      assert.ok(metrics.after.scrolledX > 0, JSON.stringify(metrics));
      assert.match(metrics.after.percentText, /%/u);
      assert.ok(
        metrics.after.percentRight <= metrics.after.dockRight + 1 &&
          metrics.after.percentRight <= metrics.after.viewportRight + 1,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.after.lastRowTop >= metrics.after.dockTop - 1 &&
          metrics.after.lastRowBottom <= metrics.after.dockBottom + 1,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.after.viewportBottom >= metrics.after.lastRowBottom - 1,
        JSON.stringify(metrics),
      );
    } finally {
      await positionsPage.close();
    }

    const clampedPage = await mountTableWidget(
      browser,
      output,
      "positions-clamped",
      {
        width: 360,
        height: 240,
      },
    );
    try {
      await clampedPage.getByRole("button", { name: "보유종목8" }).waitFor();
      const clamped = await clampedPage.evaluate(() => {
        const host = globalThis.document.querySelector("[data-clamped-host]");
        const surface = globalThis.document.querySelector(
          "[data-widget-table]",
        );
        const viewport = surface.querySelector("[data-scroll-viewport]");
        const table = viewport.querySelector("table");
        const lastRow = [...table.querySelectorAll("tbody tr")].at(-1);
        const before = {
          surfaceHeight: surface.getBoundingClientRect().height,
          tableHeight: table.getBoundingClientRect().height,
          viewportClientHeight: viewport.clientHeight,
          viewportScrollHeight: viewport.scrollHeight,
          viewportClientWidth: viewport.clientWidth,
          viewportScrollWidth: viewport.scrollWidth,
          viewportBottom: viewport.getBoundingClientRect().bottom,
          lastRowBottom: lastRow.getBoundingClientRect().bottom,
        };
        host.scrollTop = host.scrollHeight;
        viewport.scrollLeft = viewport.scrollWidth;
        const hostRect = host.getBoundingClientRect();
        const viewportRect = viewport.getBoundingClientRect();
        const lastRowRect = lastRow.getBoundingClientRect();
        const percentSpan = [
          ...lastRow.lastElementChild.querySelectorAll("span"),
        ].find((node) => (node.textContent ?? "").includes("%"));
        const percentRect = percentSpan?.getBoundingClientRect();
        return {
          before,
          after: {
            viewportScrollLeft: viewport.scrollLeft,
            viewportRight: viewportRect.right,
            viewportBottom: viewportRect.bottom,
            hostTop: hostRect.top,
            hostBottom: hostRect.bottom,
            lastRowTop: lastRowRect.top,
            lastRowBottom: lastRowRect.bottom,
            percentText: percentSpan?.textContent ?? "",
            percentRight: percentRect?.right ?? -1,
          },
        };
      });
      assert.ok(
        clamped.before.surfaceHeight >= clamped.before.tableHeight - 1,
        JSON.stringify(clamped),
      );
      assert.ok(
        clamped.before.viewportScrollHeight <=
          clamped.before.viewportClientHeight + 1,
        JSON.stringify(clamped),
      );
      assert.ok(
        clamped.before.viewportScrollWidth > clamped.before.viewportClientWidth,
        JSON.stringify(clamped),
      );
      assert.ok(
        clamped.before.viewportBottom >= clamped.before.lastRowBottom - 1,
        JSON.stringify(clamped),
      );
      assert.ok(clamped.after.viewportScrollLeft > 0, JSON.stringify(clamped));
      assert.match(clamped.after.percentText, /%/u);
      assert.ok(
        clamped.after.percentRight <= clamped.after.viewportRight + 1,
        JSON.stringify(clamped),
      );
      assert.ok(
        clamped.after.lastRowTop >= clamped.after.hostTop - 1 &&
          clamped.after.lastRowBottom <= clamped.after.hostBottom + 1,
        JSON.stringify(clamped),
      );
    } finally {
      await clampedPage.close();
    }

    const allocationPage = await mountTableWidget(
      browser,
      output,
      "allocation",
      {
        width: 360,
        height: 220,
      },
    );
    try {
      await allocationPage.getByText("섹터비중4", { exact: true }).waitFor();
      const bounds = await allocationPage.evaluate(() => {
        const dock = globalThis.document.querySelector(
          '[data-dock-content="allocation"]',
        );
        const surfaces = [
          ...globalThis.document.querySelectorAll("[data-widget-table]"),
        ];
        const tables = [...globalThis.document.querySelectorAll("table")];
        const viewports = surfaces.map((surface) =>
          surface.querySelector("[data-scroll-viewport]"),
        );
        const initial = {
          tables: tables.map((table) => {
            const rect = table.getBoundingClientRect();
            return { top: rect.top, bottom: rect.bottom, height: rect.height };
          }),
          surfaces: surfaces.map((surface) => {
            const rect = surface.getBoundingClientRect();
            return { top: rect.top, bottom: rect.bottom, height: rect.height };
          }),
          viewports: viewports.map((viewport) => ({
            clientHeight: viewport.clientHeight,
            scrollHeight: viewport.scrollHeight,
          })),
        };
        dock.scrollTop = dock.scrollHeight;
        const dockRect = dock.getBoundingClientRect();
        const lastRowRect = tables[1]
          .querySelector("tbody tr:last-child")
          .getBoundingClientRect();
        return {
          initial,
          scrolled: {
            dockTop: dockRect.top,
            dockBottom: dockRect.bottom,
            lastRowTop: lastRowRect.top,
            lastRowBottom: lastRowRect.bottom,
          },
        };
      });
      assert.equal(bounds.initial.tables.length, 2);
      assert.equal(bounds.initial.surfaces.length, 2);
      for (let index = 0; index < 2; index += 1) {
        assert.ok(
          bounds.initial.surfaces[index].height >=
            bounds.initial.tables[index].height - 1,
          JSON.stringify(bounds),
        );
        assert.ok(
          bounds.initial.viewports[index].scrollHeight <=
            bounds.initial.viewports[index].clientHeight + 1,
          JSON.stringify(bounds),
        );
      }
      assert.ok(
        bounds.initial.tables[0].bottom <= bounds.initial.tables[1].top + 0.5,
        JSON.stringify(bounds),
      );
      assert.ok(
        bounds.initial.surfaces[0].bottom <=
          bounds.initial.surfaces[1].top + 0.5,
        JSON.stringify(bounds),
      );
      assert.ok(
        bounds.scrolled.lastRowTop >= bounds.scrolled.dockTop - 1 &&
          bounds.scrolled.lastRowBottom <= bounds.scrolled.dockBottom + 1,
        JSON.stringify(bounds),
      );
    } finally {
      await allocationPage.close();
    }

    for (const [mode, scrollerSelector] of [
      ["briefing", '[data-dock-content="briefing"]'],
      ["briefing-clamped", "[data-clamped-host]"],
    ]) {
      const briefingPage = await mountTableWidget(browser, output, mode, {
        width: 460,
        height: 300,
      });
      try {
        await briefingPage.getByText("주간 점검", { exact: true }).waitFor();
        await briefingPage
          .getByText(
            "지난주 보유 종목과 현금 비중이 정해 둔 기준 안에서 안정적으로 유지되었습니다.",
            { exact: true },
          )
          .waitFor();
        const metrics = await briefingPage.evaluate((selector) => {
          const scroller = globalThis.document.querySelector(selector);
          const frame = globalThis.document.querySelector(
            '[data-widget-frame="briefing"]',
          );
          const cards = [...frame.querySelectorAll("[data-widget-card]")];
          const markdown = frame.querySelector(".markdown-content");
          const initial = {
            cardCount: cards.length,
            cards: cards.map((card) => {
              const rect = card.getBoundingClientRect();
              return {
                top: rect.top,
                bottom: rect.bottom,
                height: rect.height,
              };
            }),
            markdownBottom: markdown?.getBoundingClientRect().bottom ?? -1,
            scrollerClientHeight: scroller.clientHeight,
            scrollerScrollHeight: scroller.scrollHeight,
            frameHeight: frame.getBoundingClientRect().height,
          };
          scroller.scrollTop = scroller.scrollHeight;
          const scrollerRect = scroller.getBoundingClientRect();
          const lastCardRect = cards.at(-1).getBoundingClientRect();
          return {
            initial,
            scrolled: {
              scrollTop: scroller.scrollTop,
              scrollerTop: scrollerRect.top,
              scrollerBottom: scrollerRect.bottom,
              lastCardTop: lastCardRect.top,
              lastCardBottom: lastCardRect.bottom,
            },
          };
        }, scrollerSelector);
        assert.equal(metrics.initial.cardCount, 3, JSON.stringify(metrics));
        for (const card of metrics.initial.cards) {
          assert.ok(card.height > 40, JSON.stringify(metrics));
        }
        assert.ok(
          metrics.initial.cards[0].bottom <= metrics.initial.cards[1].top + 0.5,
          `${mode}: ${JSON.stringify(metrics)}`,
        );
        assert.ok(
          metrics.initial.cards[1].bottom <= metrics.initial.cards[2].top + 0.5,
          `${mode}: ${JSON.stringify(metrics)}`,
        );
        assert.ok(
          metrics.initial.markdownBottom <= metrics.initial.cards[1].top + 0.5,
          `${mode}: ${JSON.stringify(metrics)}`,
        );
        assert.ok(
          metrics.initial.scrollerScrollHeight >
            metrics.initial.scrollerClientHeight,
          `${mode}: ${JSON.stringify(metrics)}`,
        );
        assert.ok(
          metrics.scrolled.scrollTop > 0 &&
            metrics.scrolled.lastCardTop >= metrics.scrolled.scrollerTop - 1 &&
            metrics.scrolled.lastCardBottom <=
              metrics.scrolled.scrollerBottom + 1,
          `${mode}: ${JSON.stringify(metrics)}`,
        );
      } finally {
        await briefingPage.close();
      }
    }

    const signalsPage = await mountTableWidget(browser, output, "signals", {
      width: 460,
      height: 260,
    });
    try {
      await signalsPage.getByText("NAVER", { exact: true }).waitFor();
      const scorecardToggle = signalsPage.getByRole("button", {
        name: "성적표",
      });
      await scorecardToggle.click();
      await signalsPage.getByText("model-a", { exact: true }).waitFor();
      const metrics = await signalsPage.evaluate(() => {
        const dock = globalThis.document.querySelector(
          '[data-dock-content="signals"]',
        );
        const body = globalThis.document.querySelector(
          '[data-widget-frame="signals"] [data-widget-body]',
        );
        const blocks = [...body.children].map((node) => {
          const rect = node.getBoundingClientRect();
          return { top: rect.top, bottom: rect.bottom, height: rect.height };
        });
        const before = {
          blockCount: blocks.length,
          blocks,
          dockClientHeight: dock.clientHeight,
          dockScrollHeight: dock.scrollHeight,
        };
        dock.scrollTop = dock.scrollHeight;
        const dockRect = dock.getBoundingClientRect();
        const lastRect = body.lastElementChild.getBoundingClientRect();
        return {
          before,
          after: {
            scrollTop: dock.scrollTop,
            dockBottom: dockRect.bottom,
            lastBottom: lastRect.bottom,
          },
        };
      });
      assert.equal(metrics.before.blockCount, 2, JSON.stringify(metrics));
      assert.ok(
        metrics.before.blocks[0].bottom <= metrics.before.blocks[1].top + 0.5,
        JSON.stringify(metrics),
      );
      assert.ok(
        metrics.before.dockScrollHeight > metrics.before.dockClientHeight &&
          metrics.after.scrollTop > 0 &&
          metrics.after.lastBottom <= metrics.after.dockBottom + 1,
        JSON.stringify(metrics),
      );
    } finally {
      await signalsPage.close();
    }

    const shortPage = await mountTableWidget(browser, output, "short-widget", {
      width: 460,
      height: 560,
    });
    try {
      await shortPage.getByText("주간 점검", { exact: true }).waitFor();
      const fill = await shortPage.evaluate(() => {
        const dock = globalThis.document.querySelector(
          '[data-dock-content="briefing"]',
        );
        const frame = globalThis.document.querySelector(
          '[data-widget-frame="briefing"]',
        );
        return {
          dockHeight: dock.getBoundingClientRect().height,
          frameHeight: frame.getBoundingClientRect().height,
          dockBg: globalThis.getComputedStyle(dock).backgroundColor,
          frameBg: globalThis.getComputedStyle(frame).backgroundColor,
        };
      });
      assert.ok(fill.dockHeight >= 559, JSON.stringify(fill));
      assert.ok(fill.frameHeight < fill.dockHeight, JSON.stringify(fill));
      assert.notEqual(fill.dockBg, "rgba(0, 0, 0, 0)", JSON.stringify(fill));
      assert.equal(fill.dockBg, fill.frameBg, JSON.stringify(fill));
    } finally {
      await shortPage.close();
    }
  } finally {
    await browser.close();
  }
});

test("넓은 탭 머리에서는 각 데이터 프레임의 기준 시점이 머리 슬롯에 보이고 본문 첫 줄에서 빠진다", async () => {
  await withAuditServer(async (target) => {
    const page = await target.browser.newPage({ viewport: sizes.wide });
    page.setDefaultTimeout(5000);
    try {
      await page.goto(target.url + "?s=home-stamped");
      await page.waitForFunction(() => globalThis.auditState === "ready");
      for (const [panel, name, tag] of [
        ["overview", "총평가", "평가 기준"],
        ["positions", "보유 종목", "시세 기준"],
        ["signals", "신호", "판정 기준"],
        ["holdings", "보유 자산 평가", "분석 기준"],
        ["economy", "경제와 산업 동향", "분석 기준"],
        ["allocation", "자산배분과 쏠림", "평가 기준"],
      ]) {
        const target = page.getByRole("tab", { name, exact: true });
        await target.press("Enter");
        await expect(target).toHaveAttribute("aria-selected", "true");
        const slot = page.locator(`[data-dock-slot="${panel}"]`);
        await expect(slot).toHaveAttribute("data-dock-slot-room", "label");
        const stamp = slot.locator("[data-dock-idle]");
        await expect(stamp).toBeVisible();
        await expect(stamp).toContainText(tag);
        await expect(stamp).toContainText(/\d{2}:\d{2}/u);
        const frame = page.locator(`[data-widget-frame="${panel}"]`);
        const lead = frame.locator(
          "[data-widget-card] > [data-ui-card-header]",
        );
        await expect(lead.filter({ hasText: /\d{2}:\d{2}/u })).toHaveCount(0);
      }
    } finally {
      await page.close();
    }
  });
});

test("넓은 머리 슬롯에 가장 긴 기준 시점과 조회 표시가 함께 있어도 슬롯 밖으로 넘치거나 겹치지 않고 0px 이동한다", async () => {
  await withAuditServer(async (target) => {
    const page = await target.browser.newPage({ viewport: sizes.wide });
    page.setDefaultTimeout(5000);
    await page.clock.install();
    try {
      await page.goto(target.url + "?s=home-research-stress");
      await page.waitForFunction(() => globalThis.auditState === "ready");
      await page.evaluate(() => {
        const ipc = globalThis.__TAURI_INTERNALS__;
        const invoke = ipc.invoke.bind(ipc);
        globalThis.researchBusy = "no";
        ipc.invoke = async (command, args, ...rest) => {
          const value = await invoke(command, args, ...rest);
          if (
            command === "get_data_status" &&
            args?.request?.scope === "telemetry"
          )
            return {
              ...value,
              telemetry: {
                server_now: "2026-12-10T09:00:00+09:00",
                market_link: "market-closed",
                kr_market: "closed",
                us_market: "closed",
                active_tasks: [],
                channels: [],
              },
            };
          if (command !== "get_dashboard_research") return value;
          return {
            ...value,
            candidates: {
              ...value.candidates,
              asOf: "2025-11-27T08:30:00+09:00",
              ...(globalThis.researchBusy === "yes"
                ? {
                    status: "refreshing",
                    progress: { completed: "1024", total: "1024" },
                  }
                : {}),
            },
          };
        };
      });
      await page.clock.fastForward(300100);
      await activate(page, "candidates");
      const bar = page
        .locator(".flexlayout__tabset_tabbar_outer")
        .filter({ has: page.locator('[data-dock-slot="candidates"]') });
      const slot = bar.locator('[data-dock-slot="candidates"]');
      const stamp = slot.locator("[data-dock-idle]");
      await expect(slot).toHaveAttribute("data-dock-slot-room", "label");
      await expect(stamp).toContainText("분석 기준");
      await expect(stamp).toContainText("2025-11-27 08:30");
      const body = report(page, "candidates");
      const geometry = tabbarGeometry(page, bar, candidatePoints(page, body));
      const before = await geometry();
      const badge = slot.locator('[data-dock-loading="candidates"]');
      await page.evaluate(() => {
        globalThis.researchBusy = "yes";
      });
      await page.clock.fastForward(300100);
      await expect(badge).toBeVisible();
      await expect(stamp).toBeVisible();
      assert.deepEqual(await geometry(), before);
      const [box] = await rect(slot);
      const [mark] = await rect(badge);
      const [time] = await rect(stamp);
      for (const [x, , width] of [mark, time]) {
        assert.ok(x >= box[0], `${x} < ${box[0]}`);
        assert.ok(x + width <= box[0] + box[2] + 0.5);
      }
      assert.ok(mark[0] + mark[2] <= time[0] + 0.5);
      assert.ok(mark[2] > 0);
      await page.addStyleTag({
        content: "[data-dock-idle] * { letter-spacing: 0.4em; }",
      });
      assert.deepEqual(await geometry(), before);
      const [wide] = await rect(stamp);
      const [kept] = await rect(badge);
      assert.ok(wide[0] >= box[0], `${wide[0]} < ${box[0]}`);
      assert.ok(wide[0] + wide[2] <= box[0] + box[2] + 0.5);
      assert.ok(kept[0] >= box[0] && kept[2] > 0);
      assert.ok(kept[0] + kept[2] <= wide[0] + 0.5);
    } finally {
      await page.close();
    }
  });
});
