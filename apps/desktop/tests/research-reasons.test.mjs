import assert from "node:assert/strict";
import { test } from "node:test";
import { join } from "node:path";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";

test("DashboardResearch separates empty, failure, partial sync, and AI-unavailable copy per reason", async () => {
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
    window.showTopic = (topic, section) => {
      const plain = {status:"empty",asOf:null,entries:[],sources:[]};
      const all = {holdings:plain,candidates:plain,economy:plain};
      mockCommands({getDashboardResearch:()=>({...all,[topic]:section})});
      const Report = () => useDashboardResearch(()=>{})(topic).content;
      return render(h(QueryClientProvider,{client:createAppQueryClient()},h(Report)));
    };
    window.showIpcError = (topic) => {
      mockCommands({getDashboardResearch:()=>Promise.reject(new Error("ipc down"))});
      const Report = () => useDashboardResearch(()=>{})(topic).content;
      return render(h(QueryClientProvider,{client:createAppQueryClient()},h(Report)));
    };
  `);
  try {
    const w = bundle.open();

    const noHoldings = w.showTopic("holdings", {
      status: "empty",
      reason: "noHoldings",
      asOf: null,
      entries: [],
      sources: [],
      notices: [],
    });
    assert.ok(
      await noHoldings.findByText(
        "현재 보유 중인 종목이 없어 평가할 대상이 없어요.",
        { exact: true },
      ),
    );
    w.cleanup();

    const partialHoldingsAiUnavailable = w.showTopic("holdings", {
      status: "ready",
      asOf: "2026-12-08T09:00:00+09:00",
      entries: [],
      sources: [],
      notices: ["partialAccountSync", "aiSummaryUnavailable"],
    });
    assert.ok(
      await partialHoldingsAiUnavailable.findByText(
        "일부 계좌의 동기화가 끝나지 않아 확인된 보유 내역 기준으로 먼저 계산했어요.",
        { exact: true },
      ),
    );
    assert.ok(
      partialHoldingsAiUnavailable.getByText(
        "AI 요약을 만들지 못해 확인된 지표와 근거 자료만 먼저 보여 드려요.",
        { exact: true },
      ),
    );
    assert.equal(
      partialHoldingsAiUnavailable.queryByText(
        "AI 요약을 만들지 못해 정량 지표와 비교표만 먼저 보여 드려요.",
        { exact: true },
      ),
      null,
    );
    w.cleanup();

    const economyAiUnavailable = w.showTopic("economy", {
      status: "ready",
      asOf: "2026-12-08T09:00:00+09:00",
      entries: [],
      sources: [],
      notices: ["aiSummaryUnavailable"],
    });
    assert.ok(
      await economyAiUnavailable.findByText(
        "AI 요약을 만들지 못해 확인된 지표와 근거 자료만 먼저 보여 드려요.",
        { exact: true },
      ),
    );
    assert.equal(
      economyAiUnavailable.queryByText(
        "AI 요약을 만들지 못해 정량 지표와 비교표만 먼저 보여 드려요.",
        { exact: true },
      ),
      null,
    );
    w.cleanup();

    const noQualified = w.showTopic("candidates", {
      status: "empty",
      reason: "noQualifiedCandidates",
      asOf: null,
      entries: [],
      sources: [],
    });
    assert.ok(
      await noQualified.findByText(
        "이번 조사에서 기준을 통과한 새 종목 후보가 없어요.",
        { exact: true },
      ),
    );
    w.cleanup();

    const aiUnavailableWithRows = w.showTopic("candidates", {
      status: "ready",
      asOf: "2026-12-08T09:00:00+09:00",
      entries: [],
      sources: [],
      notices: ["aiSummaryUnavailable", "partialAccountSync"],
      comparisonRows: [
        {
          symbol: "000660",
          displayName: "SK하이닉스",
          role: "candidate",
          detail: "available",
          data: "keyMissing",
          scores: null,
        },
      ],
    });
    assert.ok(
      await aiUnavailableWithRows.findByText(
        "AI 요약을 만들지 못해 정량 지표와 비교표만 먼저 보여 드려요.",
        { exact: true },
      ),
    );
    assert.ok(aiUnavailableWithRows.getByText("SK하이닉스", { exact: true }));
    assert.equal(
      aiUnavailableWithRows.queryByText("이번 조사 결과를 불러오지 못했어요.", {
        exact: true,
      }),
      null,
    );
    w.cleanup();

    const syncPending = w.showTopic("holdings", {
      status: "failed",
      reason: "accountSyncPending",
      asOf: null,
      entries: [],
      sources: [],
    });
    assert.ok(
      await syncPending.findByText(
        "토스증권 보유 내역을 아직 불러오지 못해 조사하지 못했어요. 계좌 동기화 뒤 자동으로 다시 확인해요.",
        { exact: true },
      ),
    );
    w.cleanup();

    const timedOut = w.showTopic("candidates", {
      status: "failed",
      reason: "timedOut",
      asOf: null,
      entries: [],
      sources: [],
    });
    assert.ok(
      await timedOut.findByText(
        "조사 시간이 초과되어 결과를 끝까지 만들지 못했어요. 다음 갱신 때 다시 시도해요.",
        { exact: true },
      ),
    );
    w.cleanup();

    const ipcErr = w.showIpcError("economy");
    assert.ok(
      await ipcErr.findByText(
        "조사 결과를 불러오지 못했어요. 잠시 뒤 자동으로 다시 시도해요.",
        { exact: true },
      ),
    );
    assert.equal(
      ipcErr.queryByText(
        "앱에서 조사 데이터를 읽는 중 문제가 생겼어요. 잠시 뒤 다시 불러와요.",
        { exact: true },
      ),
      null,
    );
    w.cleanup();
  } finally {
    bundle.close();
  }
});
