import assert from "node:assert/strict";
import test from "node:test";
import { fixtureSource, waitForText } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

const bundleSource = `
  import { createElement as h } from "react";
  import { render, cleanup, waitFor } from "@testing-library/react";
  import { App } from APP_ENTRY;
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands } from MOCK_IPC_ENTRY;
  import { responses } from RESPONSES_ENTRY;
  ${fixtureSource}
  ${waitForText}
  window.cleanup = cleanup;

  const signed = (amount, rate, direction) => ({ amount, rate: fx.pct(rate), direction });
  const portfolio = (overrides) => ({
    recordedAt: fx.at("2026-11-25T09:30:00+09:00"),
    connection: "live",
    totalApproximate: fx.krw("3500000"),
    exchangeRate: { kind: "mid-rate", at: fx.at("2026-11-25T09:00:00+09:00") },
    usdConversion: {
      krwPerUsd: fx.krw("1300"),
      holdingsKrw: fx.krw("1170000"),
      buyingPowerKrw: fx.krw("0"),
      profitKrw: signed(fx.krw("-26000"), "-10.00", "down"),
    },
    currencies: [
      {
        currency: "KRW",
        holdings: fx.krw("2330000"),
        buyingPower: fx.krw("0"),
        profit: { state: "ready", profit: signed(fx.krw("1000"), "0.05", "up"), purchase: fx.krw("2000000"), basis: "exact" },
      },
      {
        currency: "USD",
        holdings: fx.usd("900.00"),
        buyingPower: fx.usd("0.00"),
        profit: { state: "ready", profit: signed(fx.usd("-20.00"), "-10.00", "down"), purchase: fx.usd("200.00"), basis: "exact" },
      },
    ],
    holdings: [],
    today: undefined,
    unrealized: { state: "ready", profit: signed(fx.krw("-25000"), "-1.11", "down"), purchase: fx.krw("2260000"), basis: "approximate" },
    holdingsWithoutCost: fx.dec("1"),
    ...overrides,
  });

  window.mount = (view) => {
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({ portfolio: () => fx.ok(view) }),
      }),
    );
  };
  window.views = {
    ready: () => portfolio({}),
    missingFx: () =>
      portfolio({
        usdConversion: undefined,
        exchangeRate: undefined,
        totalCoverage: "partial",
        unrealized: { state: "missing-fx" },
        holdingsWithoutCost: undefined,
      }),
    missingPrice: () =>
      portfolio({
        unrealized: { state: "missing-price" },
        currencies: [
          { currency: "KRW", holdings: fx.krw("2330000"), buyingPower: fx.krw("0"), profit: { state: "missing-price" } },
          { currency: "USD", holdings: fx.usd("900.00"), buyingPower: fx.usd("0.00"), profit: { state: "missing-fx" } },
        ],
        usdConversion: undefined,
        holdingsWithoutCost: undefined,
      }),
    empty: () =>
      portfolio({
        unrealized: { state: "empty" },
        currencies: [
          { currency: "KRW", holdings: fx.krw("0"), buyingPower: fx.krw("5000"), profit: { state: "empty" } },
          { currency: "USD", holdings: fx.usd("0.00"), buyingPower: fx.usd("0.00"), profit: { state: "empty" } },
        ],
        usdConversion: undefined,
        holdingsWithoutCost: undefined,
      }),
  };
`;

const rowOf = (view, label) => {
  const header = view.getByText(label, { exact: true });
  const row = header.closest("tr");
  assert.ok(row, label);
  return row;
};

test("전체 평가손익은 금액·수익률과 매입 원금, 환산 근사와 매입가 없는 종목 수를 보인다", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();
    const view = w.mount(w.views.ready());
    await w.waitText(view, "전체 평가손익");
    const total = rowOf(view, "전체 평가손익").textContent;
    assert.ok(total.includes("25,000원"));
    assert.ok(total.includes("1.11%"));
    assert.ok(total.includes("매입 원금"));
    assert.ok(total.includes("2,260,000원"));
    assert.ok(total.includes("대비"));
    assert.ok(total.includes("달러 손익은 근사 환산"));
    const page = view.container.textContent;
    assert.ok(
      page.includes("달러 손익은 총평가와 같은 환율로 원화 환산한 근사값"),
    );
    assert.ok(page.includes("매입가가 없어 평가손익에서 뺀 종목 수"));
    const header = rowOf(view, "통화");
    assert.equal(header.cells.length, 3);
    assert.equal(header.cells[1].textContent, "평가·손익");
    const won = rowOf(view, "원화").cells[1].textContent;
    assert.ok(won.includes("2,330,000원") && won.includes("1,000원"));
    assert.ok(rowOf(view, "달러").cells[1].textContent.includes("20.00"));
    assert.ok(
      rowOf(view, "달러의 원화 환산액").cells[1].textContent.includes(
        "26,000원",
      ),
    );
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("환율이나 현재가를 못 받으면 0으로 치지 않고 이유를 보인다", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();
    const noFx = w.mount(w.views.missingFx());
    await w.waitText(noFx, "전체 평가손익");
    const fxRow = rowOf(noFx, "전체 평가손익").textContent;
    assert.ok(fxRow.includes("환율을 받지 못해 원화·달러 합산 대기"));
    assert.equal(fxRow.includes("원금"), false);
    assert.equal(noFx.container.textContent.includes("뺀 종목"), false);
    assert.equal(
      noFx.container.textContent.includes("같은 환율로 원화 환산한"),
      false,
    );
    assert.ok(rowOf(noFx, "달러").cells[1].textContent.includes("20.00"));
    w.cleanup();

    const noPrice = w.mount(w.views.missingPrice());
    await w.waitText(noPrice, "전체 평가손익");
    assert.ok(
      rowOf(noPrice, "전체 평가손익").textContent.includes(
        "현재가를 받지 못한 종목이 있어 계산 대기",
      ),
    );
    assert.ok(
      rowOf(noPrice, "원화").cells[1].textContent.endsWith(
        "현재가 없어 손익 대기",
      ),
    );
    assert.ok(
      rowOf(noPrice, "달러").cells[1].textContent.endsWith(
        "환율 없어 손익 대기",
      ),
    );
    w.cleanup();

    const empty = w.mount(w.views.empty());
    await w.waitText(empty, "전체 평가손익");
    assert.ok(
      rowOf(empty, "전체 평가손익").textContent.includes(
        "매입 원금이 있는 보유 종목 없음",
      ),
    );
    assert.equal(rowOf(empty, "달러").cells[1].textContent, "$0.00");
    w.cleanup();
  } finally {
    bundle.close();
  }
});
