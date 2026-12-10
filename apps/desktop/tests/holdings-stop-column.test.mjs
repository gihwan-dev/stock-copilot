import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";
import { fixtureSource } from "./screen-fixtures.mjs";

const card = join(desktopRoot, "src/features/portfolio/ui/HoldingsCard.tsx");
const ds = join(desktopRoot, "src/shared/ds/index.ts");
const widgetFrame = join(desktopRoot, "src/shared/ds/WidgetFrame.tsx");
const source = `
  import { createElement } from "react";
  import { render, cleanup } from "@testing-library/react";
  import { HoldingsCard } from ${JSON.stringify(card)};
  import { Table } from ${JSON.stringify(ds)};
  import { WidgetFrame } from ${JSON.stringify(widgetFrame)};
  ${fixtureSource}
  window.cleanup = cleanup;
  const holding = (id, name) => ({
    id: fx.id(id), name: fx.free(name), ticker: fx.free(id),
    quantity: fx.qty("10"), value: fx.krw("714000"),
    profit: { amount: fx.krw("50000"), rate: fx.pct("7.53"), direction: "up" },
    trading: "trading",
  });
  const stop = (standing, line, gap, storedAt) => ({
    kind: "ready",
    stop: { line: fx.krw(line), gapRate: fx.pct(gap), standing },
    storedAt,
  });
  window.show = (stops) => render(createElement(HoldingsCard, {
    holdings: [
      holding("005930", "삼성전자"),
      holding("000660", "SK하이닉스"),
      holding("035420", "NAVER"),
      holding("051910", "LG화학"),
      holding("005380", "현대차"),
    ],
    stops,
    onOpenInstrument: () => {},
    onOpenTransactions: () => {},
  }));
  window.ready = () => ({
    status: "ready",
    data: { rows: [
      { id: fx.id("005930"), reading: stop("holding", "64000", "10.36") },
      { id: fx.id("000660"), reading: stop("breached", "62286", "3.58") },
      { id: fx.id("035420"), reading: { kind: "no-entry" } },
      { id: fx.id("005380"), reading: { kind: "delayed" } },
    ] },
  });
  window.stored = () => ({
    status: "ready",
    data: { rows: [
      {
        id: fx.id("005930"),
        reading: stop("price-below", "64000", "-1.20", fx.at("2026-12-04T15:30:00+09:00")),
      },
      {
        id: fx.id("000660"),
        reading: stop("holding", "60000", "4.00", fx.at("2026-12-04T15:30:00+09:00")),
      },
    ] },
  });
  window.showMixed = (stops) => render(createElement(HoldingsCard, {
    holdings: [
      holding("005930", "삼성전자"),
      {
        id: fx.id("AAPL"), name: fx.free("애플"), ticker: fx.free("AAPL"),
        quantity: fx.qty("3"), value: fx.usd("600.00"),
        profit: { amount: fx.usd("20.00"), rate: fx.pct("3.45"), direction: "up" },
        trading: "trading",
      },
    ],
    stops,
    onOpenInstrument: () => {},
    onOpenTransactions: () => {},
  }));
  window.showInWidget = (stops) => render(createElement(
    WidgetFrame,
    { panel: "positions", title: fx.free("보유 종목"), loading: {phase:"idle", label:fx.free("갱신 중")} },
    createElement(HoldingsCard, {
      holdings: [
        holding("005930", "삼성전자"),
        holding("000660", "SK하이닉스"),
      ],
      stops,
      onOpenInstrument: () => {},
      onOpenTransactions: () => {},
    }),
  ));
  window.showEmbeddedGroup = () => render(createElement(
    Table.Root,
    { frame: "embedded" },
    createElement(
      Table.Body,
      { group: fx.free("원화 (KRW)") },
      createElement(
        Table.Row,
        null,
        createElement(Table.Cell, null, fx.free("행")),
      ),
    ),
  ));
`;

const stopCell = (view, name) =>
  view.getByRole("button", { name }).closest("tr").lastElementChild;

test("보유 표의 손절선 열은 행마다 선, 거리, 이탈 여부를 보인다", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const view = w.show(w.ready());
    const held = stopCell(view, "삼성전자");
    assert.equal(held.cellIndex, 4);
    assert.match(held.textContent, /64,000/u);
    assert.match(held.textContent, /현재가와 거리/u);
    assert.match(held.textContent, /10\.36%/u);
    const breached = stopCell(view, "SK하이닉스");
    assert.match(breached.textContent, /62,286/u);
    assert.match(breached.textContent, /3\.58%/u);
    assert.match(breached.textContent, /전일 종가 이탈/u);
    const breachedLines = [
      ...breached.querySelectorAll("div.flex.flex-col.gap-space-1 > div"),
    ].map((line) => line.textContent);
    assert.deepEqual(breachedLines, ["62,286원", "3.58%", "전일 종가 이탈"]);
    assert.equal(stopCell(view, "NAVER").textContent, "매입가 없음");
    assert.equal(stopCell(view, "LG화학").textContent, "계산 불가");
    assert.equal(stopCell(view, "현대차").textContent, "시세 확인 지연");
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("시세 대신 저장가로 판정한 행은 현재가라고 하지 않고 저장 시각을 밝힌다", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const view = w.show(w.stored());
    const below = stopCell(view, "삼성전자").textContent;
    assert.match(below, /저장가가 선 아래/u);
    assert.match(below, /저장가 기준 시각/u);
    assert.doesNotMatch(below, /현재가/u);
    const held = stopCell(view, "SK하이닉스").textContent;
    assert.match(held, /저장가와 거리/u);
    assert.doesNotMatch(held, /현재가/u);
    w.cleanup();
    const live = w.show(w.ready());
    assert.doesNotMatch(stopCell(live, "삼성전자").textContent, /저장가/u);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("손절선을 받는 중, 못 받음, 자료 없음을 값 없이 구분해 보인다", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    for (const [stops, shown] of [
      [{ status: "loading" }, "확인 중"],
      [
        {
          status: "error",
          failure: { kind: "command", error: { kind: "retryable" } },
        },
        "불러오지 못함",
      ],
      [{ status: "empty" }, "계산 불가"],
    ]) {
      const view = w.show(stops);
      for (const name of ["삼성전자", "SK하이닉스", "NAVER", "LG화학"]) {
        assert.equal(stopCell(view, name).textContent, shown);
      }
      assert.equal(view.container.textContent.includes("64,000"), false);
      w.cleanup();
    }
  } finally {
    bundle.close();
  }
});

test("원화·달러 그룹 헤더는 5열 전체를 병합하고 손절선 셀은 줄바꿈을 막는다", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const view = w.showMixed({
      status: "error",
      failure: { kind: "timeout" },
    });
    const groups = [...view.container.querySelectorAll('th[scope="rowgroup"]')];
    assert.deepEqual(
      groups.map((th) => [th.textContent, th.colSpan]),
      [
        ["원화 종목 (KRW)", 5],
        ["달러 종목 (USD)", 5],
      ],
    );
    const cell = stopCell(view, "삼성전자");
    assert.equal(cell.textContent, "불러오지 못함");
    assert.equal(cell.classList.contains("whitespace-nowrap"), true);
    w.cleanup();
    const embedded = w.showEmbeddedGroup();
    const embeddedGroup = embedded.container.querySelector(
      'th[scope="rowgroup"]',
    );
    assert.equal(embeddedGroup?.colSpan, 4);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("대시보드 위젯 안 보유 표는 중첩 세로 스크롤 없이 가로 스크롤 영역을 유지한다", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const view = w.showInWidget(w.ready());
    const card = view.container.querySelector("[data-widget-card]");
    assert.ok(card);
    const surface = card.querySelector("[data-widget-table]");
    assert.ok(surface);
    assert.equal(surface.classList.contains("scroll-flex"), false);
    const viewports = [...card.querySelectorAll("[data-scroll-viewport]")];
    assert.equal(viewports.length, 1);
    assert.equal(viewports[0].classList.contains("scroll-viewport-x"), true);
    assert.equal(viewports[0].classList.contains("scroll-viewport-y"), false);
    assert.equal(
      viewports[0].classList.contains("scroll-viewport-both"),
      false,
    );
    assert.ok(viewports[0].querySelector("table"));
    w.cleanup();
  } finally {
    bundle.close();
  }
});
