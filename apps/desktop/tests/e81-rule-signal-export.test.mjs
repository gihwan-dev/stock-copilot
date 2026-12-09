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

  const readyView = {
    status: "ready",
    version: "current-only",
    older: fx.dec("0"),
    minimum: fx.dec("20"),
    asOf: fx.at("2026-12-06T21:00:00+09:00"),
    rules: [
      {
        id: fx.id("buy"),
        direction: "buy",
        signals: fx.dec("14"),
        horizons: [
          {
            id: fx.id("buy:5"),
            horizon: "5",
            resolved: fx.dec("0"),
            pending: fx.dec("14"),
            unavailable: fx.dec("0"),
            summary: { readiness: "too-few" },
            responses: [],
          },
        ],
      },
    ],
  };

  window.calls = { exported: 0 };
  window.mountExport = (outcome) => {
    window.calls = { exported: 0 };
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          scorecard: () => fx.ok({ combinations: [] }),
          ruleScorecard: () => fx.ok(readyView),
          exportRuleSignals: () => {
            window.calls.exported += 1;
            if (outcome === "ok") {
              return fx.ok({
                exportedCount: fx.dec("14"),
                savedPath: fx.free("/tmp/exports/rule-signals/rule-signals-latest.json"),
                exportedAt: fx.at("2026-12-06T21:00:00+09:00"),
              });
            }
            return fx.fail("retryable");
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

test("E-81 stage 3 manual rule signal export shows count, saved path, and error feedback", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();

    const okView = w.mountExport("ok");
    await openRules(w, okView);
    await w.waitText(okView, "평가용 기록 내보내기");
    w.click(okView.getByRole("button", { name: "평가용 기록 내보내기" }));
    const doneText = await w.waitText(okView, "평가용 기록을 저장했어요");
    assert.equal(w.calls.exported, 1);
    assert.ok(doneText.includes("저장한 기록 수"));
    assert.ok(doneText.includes("14"));
    assert.ok(
      doneText.includes("/tmp/exports/rule-signals/rule-signals-latest.json"),
    );
    w.cleanup();

    const failView = w.mountExport("err");
    await openRules(w, failView);
    await w.waitText(failView, "평가용 기록 내보내기");
    w.click(failView.getByRole("button", { name: "평가용 기록 내보내기" }));
    await w.waitText(failView, "평가용 기록을 내보내지 못했어요");
    assert.equal(w.calls.exported, 1);
    w.cleanup();
  } finally {
    bundle.close();
  }
});
