import assert from "node:assert/strict";
import test from "node:test";
import { fixtureSource } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

const known = (percent, direction) => ({ state: "known", percent, direction });

const digest = {
  warning_count: "1",
  caution_count: "0",
  reference_count: "1",
  total: {
    state: "known",
    amount: { amount: "-2200", currency: "KRW" },
    direction: "down",
  },
  total_scope: "partial",
  entries: [
    {
      symbol: "005930",
      name: "삼성전자",
      importance: "warning",
      reason: "rights-offering",
      change: known("-7.50", "down"),
      contribution: known("-0.60", "down"),
      weight: known("8.00", "up"),
      summary: "유상증자 결정 뒤 급락",
      market: "kr",
      coverage: "collected",
      evidence_count: "2",
      causes: [
        {
          kind: "disclosure",
          certainty: "confirmed",
          text: "유상증자를 결정했다고 공시했다",
          cites: ["1"],
        },
        {
          kind: "supply",
          certainty: "candidate",
          text: "외국인 매도가 이어졌다는 보도",
          cites: ["2"],
        },
      ],
      conflicts: [{ first: "1", second: "2" }],
    },
    {
      symbol: "AAPL",
      name: "애플",
      importance: "reference",
      reason: "routine",
      change: { state: "no-daily-change", percent: "", direction: "flat" },
      contribution: {
        state: "no-exchange-rate",
        percent: "",
        direction: "flat",
      },
      weight: { state: "no-exchange-rate", percent: "", direction: "flat" },
      summary: "",
      market: "us",
      coverage: "collected",
      evidence_count: "0",
      causes: [],
      conflicts: [],
    },
  ],
  market: [{ text: "코스피가 약세로 마감했다", cites: ["1"] }],
  market_figures: { state: "unavailable", lines: [] },
  account: "access-blocked",
};

test("J-07 a structured briefing shows a collapsed per-instrument list with code figures", async () => {
  const bundle = await screenDom(`
    import { createElement as h } from "react";
    import { render, fireEvent, cleanup, waitFor } from "@testing-library/react";
    import { App } from APP_ENTRY;
    import { createAppQueryClient } from QUERY_ENTRY;
    import { getBriefings } from IPC_ENTRY;
    import { mockCommands } from MOCK_IPC_ENTRY;
    import { responses } from RESPONSES_ENTRY;
    ${fixtureSource}
    window.waitText = async (view, needle) => {
      await waitFor(
        () => {
          if (!(view.container.textContent ?? "").includes(needle)) {
            throw new Error("missing text: " + needle);
          }
        },
        { timeout: 15000 },
      );
      return view.container.textContent ?? "";
    };
    window.cleanup = cleanup;
    window.click = (element) => fireEvent.click(element);
    window.mount = (wire, initialPath) => {
      mockCommands({
        appVersion: () => responses.appVersion,
        getBriefings: () => wire,
      });
      return render(
        h(App, {
          initialPath,
          queryClient: createAppQueryClient(),
          sources: fx.sources({ briefings: getBriefings }),
        }),
      );
    };
    window.recorded = responses.getBriefings;
  `);
  try {
    const w = bundle.open();
    const latest = { ...w.recorded.latest, body: "", digest };

    const full = w.mount({ latest, past: [] }, "/briefing");
    const page = await w.waitText(full, "삼성전자");
    for (const needle of [
      "경고",
      "유상증자 공시",
      "유상증자 결정 뒤 급락",
      "일간 손익 합계",
      "수치 없음",
      "환율을 받지 못했어요",
      "부분 합계 기준이에요",
      "직전 미국장 기준",
      "시장 전체",
      "시장 지표를 받지 못했어요",
      "코스피가 약세로 마감했다",
      "매매 권유가 아니에요",
      "토스증권이 계좌 조회를 허용하지 않았어요",
    ])
      assert.ok(page.includes(needle), needle);
    const toggles = ["삼성전자", "애플"].map((name) =>
      full.getByRole("button", { name: `원인과 근거 보기${name}` }),
    );
    for (const toggle of toggles)
      assert.equal(toggle.getAttribute("aria-expanded"), "false");
    w.click(toggles[0]);
    const opened = await w.waitText(full, "보도 수치 충돌");
    assert.equal(toggles[0].getAttribute("aria-expanded"), "true");
    assert.ok(opened.includes("확인됨"));
    assert.ok(opened.includes("후보"));
    assert.ok(full.getByRole("button", { name: "종목 화면으로" }));
    w.cleanup();

    const home = w.mount({ latest, past: [] }, "/");
    const card = await w.waitText(home, "삼성전자");
    assert.ok(card.includes("경고"));
    assert.equal(card.includes("애플"), false);
    assert.equal(
      home
        .queryAllByRole("button")
        .filter((button) => button.textContent.includes("원인과 근거 보기"))
        .length,
      0,
    );
    w.cleanup();
  } finally {
    bundle.close();
  }
});
