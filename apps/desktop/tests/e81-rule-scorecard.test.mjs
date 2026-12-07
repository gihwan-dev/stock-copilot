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
  window.type = (element, value) => fireEvent.change(element, { target: { value } });

  const tooFew = { readiness: "too-few" };
  const ready = (interval, stock = "2.4", benchmark = "0.8", excess = "1.6", mae = "3.1") => ({
    readiness: "ready",
    stock: fx.pct(stock),
    benchmark: fx.pct(benchmark),
    excess: fx.pct(excess),
    mae: fx.pct(mae),
    interval,
  });
  const horizon = (direction, days, summary) => ({
    id: fx.id(direction + ":" + days),
    horizon: days,
    resolved: fx.dec("24"),
    pending: fx.dec("6"),
    unavailable: fx.dec("2"),
    summary,
    responses: [
      { id: fx.id(direction + ":" + days + ":executed"), group: "executed", resolved: fx.dec("9"), summary: tooFew },
      { id: fx.id(direction + ":" + days + ":skipped"), group: "skipped", resolved: fx.dec("8"), summary: tooFew },
      { id: fx.id(direction + ":" + days + ":unanswered"), group: "unanswered", resolved: fx.dec("7"), summary: tooFew },
    ],
  });

  window.scenarios = {
    loading: () => fx.never,
    empty: () => () =>
      fx.ok({ status: "empty", version: "current-only", older: fx.dec("0"), minimum: fx.dec("20"), rules: [] }),
    error: () => () => fx.fail("retryable"),
    ready: () => () =>
      fx.ok({
        status: "ready",
        version: "older-excluded",
        older: fx.dec("3"),
        minimum: fx.dec("20"),
        rules: [
          {
            id: fx.id("buy"),
            direction: "buy",
            signals: fx.dec("32"),
            horizons: [
              horizon("buy", "5", ready({ low: fx.pct("-0.7"), high: fx.pct("3.9") })),
              horizon("buy", "20", ready(undefined)),
              horizon("buy", "60", tooFew),
            ],
          },
          {
            id: fx.id("sell"),
            direction: "sell",
            signals: fx.dec("32"),
            horizons: [horizon("sell", "5", ready(undefined, "-3.0", "2.0", "5.0", "4.0"))],
          },
        ],
      }),
  };

  window.calls = { rule: 0 };
  window.mount = (ruleScorecard) => {
    window.calls = { rule: 0 };
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          scorecard: () => fx.ok({ combinations: [] }),
          ruleScorecard: () => {
            window.calls.rule += 1;
            return ruleScorecard();
          },
        }),
      }),
    );
  };

  window.calls2 = { skipped: [], occurrences: [] };
  window.mountCard = (snapshot) => {
    window.calls2 = { skipped: [], occurrences: [] };
    mockCommands({ appVersion: () => responses.appVersion });
    const card = {
      id: fx.id("card-1"),
      name: fx.free("예시전자"),
      ticker: fx.ticker("005930"),
      direction: "buy",
      market: "open",
      orderSwitch: "off",
      proposal: fx.id("proposal-1"),
      price: fx.krw("71200"),
      sizing: {
        kind: "sized",
        quantity: fx.qty("3"),
        amount: fx.krw("213600"),
        costs: fx.krw("320"),
        weightAfter: fx.pct("4.2"),
      },
      aiProbability: fx.pct("46"),
      trackedProbability: fx.pct("41"),
      threshold: fx.pct("38"),
      binHitRate: fx.pct("44"),
      binCount: fx.dec("12"),
      rationale: fx.free("실적 개선 근거"),
      counterargument: fx.free("환율 부담 반론"),
      sources: [],
      ...(snapshot === undefined ? {} : { snapshot: fx.id(snapshot) }),
    };
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          signals: () => fx.ok({ cards: [card] }),
          skipSignal: (...args) => {
            window.calls2.skipped.push(args);
            return fx.ok("recorded");
          },
          skipSignalOccurrence: (...args) => {
            window.calls2.occurrences.push(args);
            return fx.ok("recorded");
          },
        }),
      }),
    );
  };
`;

const openRules = async (w, view) => {
  await w.waitText(view, "성적표");
  w.click(view.getByRole("button", { name: "성적표" }));
  await w.waitText(view, "규칙 신호");
  w.click(view.getByRole("button", { name: "규칙 신호" }));
};

test("E-81 rule scorecard tab separates loading, empty, error and ready without showing small samples as results", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();

    const untouched = w.mount(w.scenarios.ready());
    await w.waitText(untouched, "성적표");
    w.click(untouched.getByRole("button", { name: "성적표" }));
    await w.waitText(untouched, "아직 판정된 추정이 없어요");
    assert.equal(w.calls.rule, 0);
    w.cleanup();

    const loading = w.mount(w.scenarios.loading());
    await openRules(w, loading);
    const loadingText = await w.waitText(loading, "규칙 신호");
    assert.equal(loadingText.includes("결과가 나온 신호"), false);
    w.cleanup();

    const empty = w.mount(w.scenarios.empty());
    await openRules(w, empty);
    await w.waitText(empty, "아직 기록된 규칙 신호가 없어요");
    w.cleanup();

    const failed = w.mount(w.scenarios.error());
    await openRules(w, failed);
    await w.waitText(failed, "규칙 신호 성적을 불러오지 못했어요");
    w.cleanup();

    const ready = w.mount(w.scenarios.ready());
    await openRules(w, ready);
    const text = await w.waitText(ready, "매도 신호");
    for (const label of [
      "매수 신호",
      "신호 수",
      "5거래일 뒤",
      "20거래일 뒤",
      "60거래일 뒤",
      "결과가 나온 신호",
      "기간이 아직 안 끝난 신호",
      "거래정지·가격 기록 없음 등으로 결과를 낼 수 없어 평균에서 뺀 신호",
      "산 뒤 종목 평균 수익률 (수수료·세금 뺀 값)",
      "같은 기간 지수 평균 수익률",
      "종목이 지수보다 더 오른 폭 (종목 - 지수)",
      "산 뒤 가장 깊었던 하락 폭 (평균)",
      "종목이 지수보다 더 오른 폭의 95% 범위",
      "판 뒤 종목 평균 수익률 (수수료·세금 빼지 않음)",
      "종목이 지수보다 덜 오른 폭 (지수 - 종목, 클수록 잘 판 것)",
      "판 뒤 가장 크게 오른 폭 (평균)",
      "다음 거래일 시가에 사고팔았다고 가정한 값이에요",
      "신호가 나온 날이 30일 이상 쌓이면 범위를 보여요",
      "아직 신호가 적어 수익률을 보이지 않아요",
      "규칙이 바뀌기 전 신호는 빼고 봐요",
      "내 반응별로 보기",
      "앞으로도 같다는 뜻은 아니에요",
    ]) {
      assert.ok(text.includes(label), label);
    }
    for (const internal of [
      "too-few",
      "snapshot",
      "older-excluded",
      "판정 보류",
    ]) {
      assert.equal(text.includes(internal), false, internal);
    }
    assert.equal(text.split("산 뒤 종목 평균 수익률").length - 1, 2);
    assert.equal(text.split("판 뒤 종목 평균 수익률").length - 1, 1);
    for (const misleading of [
      "지수보다 더 번 수익률",
      "보유 중 가장 깊었던 하락",
    ]) {
      assert.equal(text.includes(misleading), false, misleading);
    }
    const sell = text.slice(text.indexOf("매도 신호"));
    const order = [
      "판 뒤 종목 평균 수익률",
      "3.0",
      "같은 기간 지수 평균 수익률",
      "2.0",
      "덜 오른 폭 (지수 - 종목",
      "5.0",
      "판 뒤 가장 크게 오른 폭",
      "4.0",
    ];
    let cursor = 0;
    for (const piece of order) {
      const found = sell.indexOf(piece, cursor);
      assert.ok(found >= cursor, piece);
      cursor = found + piece.length;
    }
    w.click(ready.getAllByRole("button", { name: "내 반응별로 보기" })[0]);
    const groups = await w.waitText(ready, "주문한 신호");
    for (const label of ["건너뛴 신호", "반응하지 않은 신호"]) {
      assert.ok(groups.includes(label), label);
    }
    assert.equal(groups.split("산 뒤 종목 평균 수익률").length - 1, 2);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("E-81 skipping a card tied to a recorded rule signal records that signal, other cards use the plain skip", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();
    for (const [snapshot, occurrences, skipped] of [
      ["snap-7", 1, 0],
      [undefined, 0, 1],
    ]) {
      const view = w.mountCard(snapshot);
      await w.waitText(view, "넘기기");
      w.click(view.getByRole("button", { name: "넘기기", exact: true }));
      w.type(view.getByLabelText("넘기는 이유 (선택)"), "거래량이 적다");
      w.click(view.getByRole("button", { name: "넘기기 확인" }));
      await new Promise((resolve) => setTimeout(resolve, 20));
      assert.equal(w.calls2.occurrences.length, occurrences);
      assert.equal(w.calls2.skipped.length, skipped);
      if (occurrences === 1) {
        assert.deepEqual(Array.from(w.calls2.occurrences[0], String), [
          "card-1",
          "snap-7",
          "거래량이 적다",
        ]);
      } else {
        assert.deepEqual(Array.from(w.calls2.skipped[0], String), [
          "card-1",
          "거래량이 적다",
        ]);
      }
      w.cleanup();
    }
  } finally {
    bundle.close();
  }
});
