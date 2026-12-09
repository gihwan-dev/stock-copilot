import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";

const forbiddenWords = [
  "보정",
  "MCP",
  "세션",
  "프로필",
  "격리",
  "큐",
  "사전 점검",
  "토큰",
];

test("research and signal message catalogs stay free of UX-6 internal jargon", () => {
  const researchMessages = readFileSync(
    join(desktopRoot, "src/features/research/messages.ts"),
    "utf8",
  );
  const signalMessages = readFileSync(
    join(desktopRoot, "src/features/signal/messages.ts"),
    "utf8",
  );
  for (const word of forbiddenWords) {
    assert.equal(
      researchMessages.includes(`"${word}`) ||
        researchMessages.includes(`${word}"`),
      false,
      `research messages must not expose ${word}`,
    );
    assert.equal(
      signalMessages.includes(`"${word}`) ||
        signalMessages.includes(`${word}"`),
      false,
      `signal messages must not expose ${word}`,
    );
  }
});

test("DashboardResearch shows real scores, data-missing rows and macro key states without invented numbers", async () => {
  const research = join(
    desktopRoot,
    "src/features/research/ui/DashboardResearch.tsx",
  );
  const bundle = await screenDom(`
    import {createElement as h} from "react";
    import {render,fireEvent,cleanup} from "@testing-library/react";
    import {QueryClientProvider} from "@tanstack/react-query";
    import {createAppQueryClient} from QUERY_ENTRY;
    import {mockCommands} from MOCK_IPC_ENTRY;
    import {useDashboardResearch} from ${JSON.stringify(research)};
    window.click = fireEvent.click;
    window.cleanup = cleanup;
    window.showTopic = (topic, section) => {
      const plain = {status:"empty",asOf:null,entries:[],sources:[]};
      const all = {holdings:plain,candidates:plain,economy:plain};
      mockCommands({getDashboardResearch:()=>({...all,[topic]:section})});
      const Report = () => useDashboardResearch(()=>{})(topic);
      return render(h(QueryClientProvider,{client:createAppQueryClient()},h(Report)));
    };
  `);
  try {
    const w = bundle.open();
    const candidates = w.showTopic("candidates", {
      status: "ready",
      asOf: "2026-12-06T09:00:00+09:00",
      entries: [],
      sources: [],
      comparisonRows: [
        {
          symbol: "000660",
          displayName: "SK하이닉스",
          role: "candidate",
          detail: "available",
          data: "scored",
          scores: {
            totalScore: "82.4",
            percentileRank: "91",
            qualityScore: "85",
            valueScore: "78",
            growthScore: "80",
            momentumScore: "88",
            tier: "priorityReview",
            swapHint: "considerSwap",
            caution: "shortTermOverheated",
            fiscalYear: "2025",
          },
        },
        {
          symbol: "005930",
          displayName: "삼성전자",
          role: "held",
          detail: "available",
          data: "keyMissing",
          scores: null,
        },
      ],
    });
    assert.ok(
      (await candidates.findAllByText("82.4", { exact: true })).length >= 1,
    );
    assert.ok(
      candidates.getAllByText("우선 추천", { exact: true }).length >= 1,
    );
    assert.ok(
      candidates.getAllByText("단기 급등 과열", { exact: true }).length >= 1,
    );
    w.click(
      candidates
        .getByText("보유 종목과 비교 보기", { exact: true })
        .closest("button"),
    );
    assert.ok(candidates.getByText("데이터 없음", { exact: true }));
    assert.ok(
      candidates.getByText("DART 키가 없어 재무를 읽지 못했어요", {
        exact: true,
      }),
    );
    w.cleanup();
    const economy = w.showTopic("economy", {
      status: "ready",
      asOf: "2026-12-06T09:00:00+09:00",
      entries: [],
      sources: [],
      notices: ["aiSummaryWithheld"],
      layerCards: [
        { status: "macroKeyMissing", heldCount: 2, factors: [], metrics: [] },
      ],
    });
    assert.ok(await economy.findByText("거시 자료 없음", { exact: true }));
    assert.equal(economy.queryByText("거시 중립", { exact: true }), null);
    assert.ok(
      economy.getByText(
        "AI 요약이 확인된 수치와 맞지 않아 이번에는 보여 드리지 않아요. 아래 수치와 근거 자료를 직접 확인해 주세요.",
        { exact: true },
      ),
    );
    w.cleanup();
    const ready = w.showTopic("economy", {
      status: "ready",
      asOf: "2026-12-06T09:00:00+09:00",
      entries: [],
      sources: [],
      layerCards: [
        {
          status: "macroHeadwind",
          heldCount: 2,
          factors: [
            {
              kind: "longRate",
              latest: "4.60",
              zScore: "1.23",
              asOf: "2026-12-04",
            },
          ],
          metrics: [],
        },
      ],
    });
    assert.ok(await ready.findByText("거시 역풍", { exact: true }));
    assert.ok(ready.getByText("미 국채 10년 금리(%)", { exact: true }));
    assert.ok(ready.getByText("4.60", { exact: true }));
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("SignalCards renders near-threshold watch cards with counterargument first and zero order buttons", async () => {
  const signalCards = join(
    desktopRoot,
    "src/features/signal/ui/SignalCards.tsx",
  );
  const signalsCall = join(desktopRoot, "src/shared/ipc/signals-call.ts");
  const bundle = await screenDom(`
    import {createElement as h} from "react";
    import {render,cleanup} from "@testing-library/react";
    import {QueryClientProvider} from "@tanstack/react-query";
    import {createAppQueryClient} from QUERY_ENTRY;
    import {mockCommands} from MOCK_IPC_ENTRY;
    import {SignalCards} from ${JSON.stringify(signalCards)};
    import {getSignals,requestOrderApproval,skipSignal} from ${JSON.stringify(signalsCall)};
    window.cleanup = cleanup;
    window.showSignals = (payload) => {
      mockCommands({getSignals:()=>payload});
      const sources = {signals:getSignals,requestOrderApproval,skipSignal};
      return render(
        h(
          QueryClientProvider,
          {client:createAppQueryClient()},
          h(SignalCards,{sources,footer:h("div")})
        )
      );
    };
  `);
  try {
    const w = bundle.open();
    const view = w.showSignals({
      cards: [],
      watchCards: [
        {
          symbol: "005930",
          name: "삼성전자",
          origin: "watchlist",
          direction: "buy",
          watchState: "near_threshold",
          market: "open",
          price: { amount: "72500", currency: "KRW" },
          metConditions: [
            "close_above_long_average",
            "short_average_above_long",
            "near_year_high",
            "index_outperformance",
            "no_risk_disclosure",
          ],
          metCount: 5,
          shortfallPct: "1.8%",
          stopLine: null,
          stopMarginPct: null,
          cappedProbability: "70",
          capFlag: "capped_seventy",
          deltaVsBasePp: "+42%p",
          naturalHitsPerHundred: 70,
          sampleReadiness: "mature",
          aiCounterargument: null,
        },
      ],
    });
    assert.ok(
      await view.findByText("기준선 근접 — 주의 먼저 확인", { exact: true }),
    );
    assert.ok(view.getByText("성급한 매매 전 먼저 확인할 점", { exact: true }));
    assert.ok(view.getByText("매수 기준 6개 중", { exact: true }));
    assert.ok(
      view.getByText(
        "아직 매수 신호가 아니에요. 돌파 직전 추격 매수는 거래량 급증 뒤 단기 되돌림 위험이 커요.",
        { exact: true },
      ),
    );
    assert.ok(
      view.getByText("과신 방지를 위해 70% 상한으로 표시해요", {
        exact: true,
      }),
    );
    assert.equal(view.queryByText("주문", { exact: true }), null);
    w.cleanup();
  } finally {
    bundle.close();
  }
});
