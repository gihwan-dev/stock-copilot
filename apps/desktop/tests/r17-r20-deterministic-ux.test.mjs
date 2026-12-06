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

test("DashboardResearch renders 3-layer cards and the 7-column candidate comparison table", async () => {
  const research = join(
    desktopRoot,
    "src/features/research/ui/DashboardResearch.tsx",
  );
  const bundle = await screenDom(`
    import {createElement as h} from "react";
    import {render,cleanup} from "@testing-library/react";
    import {QueryClientProvider} from "@tanstack/react-query";
    import {createAppQueryClient} from QUERY_ENTRY;
    import {mockCommands} from MOCK_IPC_ENTRY;
    import {useDashboardResearch} from ${JSON.stringify(research)};
    window.cleanup = cleanup;
    window.showCandidates = (candidates) => {
      const plain = {status:"empty",asOf:null,entries:[],sources:[]};
      mockCommands({getDashboardResearch:()=>({holdings:plain,candidates,economy:plain})});
      const Report = () => useDashboardResearch(()=>{})("candidates");
      return render(h(QueryClientProvider,{client:createAppQueryClient()},h(Report)));
    };
  `);
  try {
    const w = bundle.open();
    const view = w.showCandidates({
      status: "ready",
      asOf: "2026-12-06T09:00:00+09:00",
      entries: [
        {
          symbol: "000660",
          displayName: "SK하이닉스",
          detail: "available",
          body: "수익성과 수급 흐름이 양호해요 [1].",
        },
      ],
      sources: [
        {
          title: "일별 시세 집계",
          url: null,
          observedAt: "2026-12-06T09:00:00+09:00",
        },
      ],
      layerCards: [
        {
          headline: "우선 검토 1종목 · 보유 대비 후보 비교 완료",
          badgeLabel: "우선 검토 1종목",
          tone: "primary",
          metrics: ["1순위 SK하이닉스(000660) 종합 82.40점"],
          counterargument:
            "단기 수급 쏠림 뒤 평균 회귀 가능성을 함께 점검하세요.",
          revisitTrigger: "매수 조건 6개 충족 및 주문 제안 생성 시 재검토",
        },
      ],
      comparisonRows: [
        {
          symbol: "000660",
          displayName: "SK하이닉스",
          role: "candidate",
          detail: "available",
          totalScore: "82.40",
          percentileRank: "91.0",
          qualityScore: "85.00",
          valueScore: "78.00",
          growthScore: "80.00",
          momentumScore: "88.00",
          tier: "priorityReview",
          swapHint: "considerSwap",
          cautionSummary: null,
        },
      ],
    });
    assert.ok(
      await view.findByText("우선 검토 1종목 · 보유 대비 후보 비교 완료", {
        exact: true,
      }),
    );
    assert.ok(view.getByText("종합점수", { exact: true }));
    assert.ok(view.getByText("지금 우선 검토", { exact: true }));
    assert.ok(view.getByText("약세 보유 대비 +15점 우위", { exact: true }));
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
          metCount: "5",
          shortfallPct: "1.8%",
          stopLine: null,
          stopMarginPct: null,
          cappedProbability: "70",
          capFlag: "capped_seventy",
          deltaVsBasePp: "+42%p",
          naturalHitsPerHundred: "70",
          sampleReadiness: "mature",
          headlineSummary: "매수 기준 6개 중 5개 충족 · 기준선 근접",
          counterargumentFirst:
            "아직 매수 신호가 아니에요. 돌파 직전 추격 매수는 되돌림 위험이 커요.",
        },
      ],
    });
    assert.ok(
      await view.findByText("기준선 근접 — 주의 먼저 확인", { exact: true }),
    );
    assert.ok(view.getByText("성급한 매매 전 먼저 확인할 점", { exact: true }));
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
