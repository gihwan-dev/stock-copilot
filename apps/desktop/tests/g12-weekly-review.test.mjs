import assert from "node:assert/strict";
import test from "node:test";
import { fixtureSource } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

test("G-12 weekly review card renders loading, empty, error retry, findings, instrument navigation, and clear states", async () => {
  const bundle = await screenDom(`
    import { createElement as h } from "react";
    import { render, fireEvent, cleanup, waitFor } from "@testing-library/react";
    import { clearMocks } from "@tauri-apps/api/mocks";
    import { App } from APP_ENTRY;
    import { createAppQueryClient } from QUERY_ENTRY;
    import { getWeeklyReview } from IPC_ENTRY;
    import { mockCommands, events } from MOCK_IPC_ENTRY;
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
    window.clearMocks = clearMocks;
    window.click = (element) => fireEvent.click(element);
    window.selected = [];
    window.mount = (weeklyReview, wire) => {
      mockCommands({
        appVersion: () => responses.appVersion,
        getBriefings: ({ request }) => {
          if (request.scope === "weekly-review") {
            return {
              latest: null,
              past: [],
              weekly_review: typeof wire === "function" ? wire() : wire,
            };
          }
          return responses.getBriefings;
        },
      });
      return render(
        h(App, {
          initialPath: "/",
          queryClient: createAppQueryClient(),
          sources: fx.sources({
            weeklyReview,
            instrumentDetail: (symbol) => {
              window.selected.push(symbol);
              return fx.never();
            },
          }),
        }),
      );
    };
    window.emit = (kind) => events.uiEvent.emit(kind);
    window.ipc = getWeeklyReview;
    window.scenarios = {
      loading: fx.never,
      empty: () => fx.ok({ status: "empty" }),
      error: () => fx.fail("retryable"),
    };
  `);
  try {
    const w = bundle.open();

    const loading = w.mount(w.scenarios.loading);
    await w.waitText(loading, "주간 점검");
    assert.equal(
      (loading.container.textContent ?? "").includes(
        "아직 주간 점검 결과가 없어요",
      ),
      false,
    );
    w.cleanup();

    const empty = w.mount(w.scenarios.empty);
    const emptyText = await w.waitText(empty, "아직 주간 점검 결과가 없어요");
    assert.equal(emptyText.includes("보유 종목"), false);
    w.cleanup();

    let attempts = 0;
    const failed = w.mount(w.ipc, () => {
      attempts += 1;
      if (attempts === 1) throw { kind: "retryable" };
      return {
        status: "ready",
        card: {
          week: "2026-11-28",
          findings_status: "checked",
          findings: [
            {
              kind: "instrument-cap",
              target: "삼성전자 (005930)",
              symbol: "005930",
              security_type: null,
              count: null,
            },
            {
              kind: "sector-cap",
              target: "반도체",
              symbol: null,
              security_type: null,
              count: null,
            },
          ],
          scorecard: "refreshed",
          narrative_status: "written",
          narrative: "한 종목과 업종 비중을 함께 점검하세요.",
        },
      };
    });
    await w.waitText(failed, "주간 점검을 불러오지 못했어요");
    w.click(failed.getByRole("button", { name: "다시 시도" }));
    const readyText = await w.waitText(
      failed,
      "한 종목과 업종 비중을 함께 점검하세요.",
    );
    assert.ok(readyText.includes("확인 필요"));
    assert.ok(readyText.includes("성적표 갱신 완료"));
    assert.ok(readyText.includes("삼성전자 (005930)"));
    assert.ok(readyText.includes("반도체"));
    w.click(failed.getByRole("button", { name: "삼성전자 (005930)" }));
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.deepEqual([...w.selected], ["005930"]);
    w.cleanup();

    const clear = w.mount(w.ipc, {
      status: "ready",
      card: {
        week: "2026-12-05",
        findings_status: "checked",
        findings: [],
        scorecard: "failed",
        narrative_status: "interrupted",
        narrative: null,
      },
    });
    const clearText = await w.waitText(clear, "이상 없음");
    assert.ok(clearText.includes("성적표 갱신 실패"));
    assert.ok(clearText.includes("채팅이 우선이라 요약을 마치지 못했어요."));
    w.cleanup();
    w.clearMocks();
  } finally {
    bundle.close();
  }
});
