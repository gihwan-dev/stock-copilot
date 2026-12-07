import assert from "node:assert/strict";
import test from "node:test";
import { fixtureSource, waitForText } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

const bundleSource = `
  import { createElement as h } from "react";
  import { render, fireEvent, cleanup, waitFor } from "@testing-library/react";
  import { clearMocks } from "@tauri-apps/api/mocks";
  import { App } from APP_ENTRY;
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands } from MOCK_IPC_ENTRY;
  import { responses } from RESPONSES_ENTRY;
  ${fixtureSource}
  ${waitForText}
  window.cleanup = cleanup;
  window.clearMocks = clearMocks;
  window.click = (element) => fireEvent.click(element);

  const card = (sizing) => ({
    id: fx.id("card-1"),
    name: fx.free("예시전자"),
    ticker: fx.ticker("005930"),
    direction: "buy",
    market: "open",
    orderSwitch: "on",
    proposal: fx.id("proposal-1"),
    price: fx.krw("35000"),
    sizing,
    aiProbability: fx.pct("46"),
    trackedProbability: fx.pct("41"),
    threshold: fx.pct("38"),
    binHitRate: fx.pct("44"),
    binCount: fx.dec("12"),
    rationale: fx.free("실적 개선 근거"),
    counterargument: fx.free("환율 부담 반론"),
    sources: [],
  });

  window.mount = (sizing) => {
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          signals: () => fx.ok({ cards: [card(sizing)] }),
        }),
      }),
    );
  };
`;

const reasons = [
  ["no-proposal", "아직 주문 제안이 없어 수량과 금액을 계산하지 않았어요."],
  ["unreadable", "주문 제안을 읽지 못해 수량과 금액을 보여 드릴 수 없어요."],
  ["price-unknown", "현재가를 받지 못해 금액을 계산할 수 없어요."],
  ["not-computable", "이 주문은 수량과 금액을 미리 계산할 수 없어요."],
];

test("E-06 a card without a sizing preview says why instead of showing made-up numbers", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();
    for (const [reason, message] of reasons) {
      const view = w.mount({ kind: "unavailable", reason });
      const shown = await w.waitText(view, message);
      assert.equal(shown.includes("최신 호가로 계산"), false, reason);
      w.click(view.getByRole("button", { name: "앱이 계산한 값" }));
      const facts = await w.waitText(view, "판정 건수");
      assert.equal(facts.includes("예상 수수료·세금"), false, reason);
      assert.equal(facts.includes("주문 후 비중"), false, reason);
      w.cleanup();
    }
  } finally {
    bundle.close();
  }
});

test("E-06 a sized card shows the computed facts and marks missing costs and weight as unknown", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();
    const view = w.mount({
      kind: "sized",
      quantity: w.fx.qty("2"),
      amount: w.fx.krw("70000"),
      costs: undefined,
      weightAfter: undefined,
    });
    await w.waitText(view, "예시전자");
    w.click(view.getByRole("button", { name: "앱이 계산한 값" }));
    const facts = await w.waitText(view, "판정 건수");
    assert.ok(facts.includes("70,000"), "금액");
    assert.ok(facts.includes("수수료 정보를 받지 못해 계산할 수 없어요"));
    assert.ok(facts.includes("계좌 정보를 읽지 못해 계산할 수 없어요"));
    w.cleanup();
  } finally {
    bundle.close();
  }
});
