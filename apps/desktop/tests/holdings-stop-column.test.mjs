import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";
import { fixtureSource } from "./screen-fixtures.mjs";

const card = join(desktopRoot, "src/features/portfolio/ui/HoldingsCard.tsx");
const source = `
  import { createElement } from "react";
  import { render, cleanup } from "@testing-library/react";
  import { HoldingsCard } from ${JSON.stringify(card)};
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
    ],
    stops,
    onOpenInstrument: () => {},
    onOpenTransactions: () => {},
  }));
  window.ready = () => ({
    status: "ready",
    data: { rows: [
      { id: fx.id("005930"), reading: stop("holding", "64000", "10.36") },
      { id: fx.id("000660"), reading: stop("breached", "62286", "-3.20") },
      { id: fx.id("035420"), reading: { kind: "no-entry" } },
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
    assert.match(breached.textContent, /종가 이탈/u);
    assert.equal(stopCell(view, "NAVER").textContent, "매입가 없음");
    assert.equal(stopCell(view, "LG화학").textContent, "계산 불가");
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
