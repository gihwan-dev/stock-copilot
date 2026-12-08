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
      const updating = economy.getByText("새 자료를 확인하고 있어요.");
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
import { HoldingsCard } from "./src/features/portfolio/ui/HoldingsCard";
import { ScrollArea } from "./src/shared/ds/ScrollArea";
import { WidgetFrame } from "./src/shared/ds/WidgetFrame";
import {
  parseEntityId,
  parseFreeText,
  parseMoney,
  parsePercentDisplay,
  parseQuantity,
  parseTicker,
} from "./src/shared/lib";
import "./src/shared/ds/theme.css";

const must = (result) => {
  if (result.kind !== "ok") throw new Error("fixture value rejected");
  return result.value;
};
const id = (v) => must(parseEntityId(v));
const free = (v) => must(parseFreeText(v));
const krw = (v) => must(parseMoney(v, "KRW"));
const pct = (v) => must(parsePercentDisplay(v));
const qty = (v) => must(parseQuantity(v));
const ticker = (v) => must(parseTicker(v));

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
        <WidgetFrame panel="positions" title={free("보유 종목")}>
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
        <WidgetFrame panel="positions" title={free("보유 종목")}>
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
  return (
    <ScrollArea direction="both" dockPanel="allocation" label={free("자산배분과 쏠림")}>
      <WidgetFrame panel="allocation" title={free("자산배분과 쏠림")}>
        <AllocationSection
          load={() => Promise.resolve({ kind: "ok", value: allocationView })}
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
  } finally {
    await browser.close();
  }
});
