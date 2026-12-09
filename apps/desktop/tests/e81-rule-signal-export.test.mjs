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

  const longSavedPath =
    "/Users/example/Library/Application Support/com.stockcopilot.desktop/exports/rule-signals/rule-signals-latest.json";

  window.calls = { exported: 0 };
  window.deferredExport = null;
  window.mountExport = (outcome) => {
    window.calls = { exported: 0 };
    window.deferredExport = null;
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
            if (outcome === "deferred-ok") {
              return new Promise((resolve) => {
                window.deferredExport = () =>
                  resolve(
                    fx.ok({
                      exportedCount: fx.dec("14"),
                      savedPath: fx.free(longSavedPath),
                      exportedAt: fx.at("2026-12-06T21:00:00+09:00"),
                    }),
                  );
              });
            }
            if (outcome === "reject") {
              return Promise.reject(new Error("export failed"));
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

const exportLiveRegion = (view, text) =>
  view
    .getByText(text, { exact: false })
    .closest('[role="status"][aria-live="polite"]');

test("E-81 stage 3 manual rule signal export preserves Zero-CLS, persistent aria-live, and error feedback", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();

    const okView = w.mountExport("deferred-ok");
    await openRules(w, okView);
    await w.waitText(okView, "평가용 기록 내보내기");
    const bodyNode = okView.getByText("매수 신호");
    const exportButton = okView.getByRole("button", {
      name: "평가용 기록 내보내기",
    });
    const liveIdle = exportLiveRegion(
      okView,
      "매주 자동으로 최신 기록을 저장해요",
    );
    assert.ok(liveIdle);
    assert.ok(
      (bodyNode.compareDocumentPosition(exportButton) &
        w.Node.DOCUMENT_POSITION_FOLLOWING) !==
        0,
    );
    assert.ok(
      (exportButton.compareDocumentPosition(liveIdle) &
        w.Node.DOCUMENT_POSITION_FOLLOWING) !==
        0,
    );
    const bodyTopBefore = bodyNode.getBoundingClientRect().top;
    const buttonTopBefore = exportButton.getBoundingClientRect().top;

    w.click(exportButton);
    await w.waitText(okView, "평가용 기록을 저장하는 중이에요");
    const livePending = exportLiveRegion(
      okView,
      "평가용 기록을 저장하는 중이에요",
    );
    assert.equal(livePending, liveIdle);
    assert.equal(exportButton.disabled, true);
    assert.equal(bodyNode.getBoundingClientRect().top, bodyTopBefore);
    assert.equal(exportButton.getBoundingClientRect().top, buttonTopBefore);

    w.deferredExport();
    const doneText = await w.waitText(okView, "평가용 기록을 저장했어요");
    const liveDone = exportLiveRegion(okView, "평가용 기록을 저장했어요");
    assert.equal(liveDone, liveIdle);
    assert.equal(
      liveDone.querySelectorAll('[aria-live], [role="status"]').length,
      0,
    );
    assert.equal(w.calls.exported, 1);
    assert.ok(doneText.includes("저장한 기록 수"));
    assert.ok(doneText.includes("14"));
    assert.ok(
      doneText.includes(
        "/Users/example/Library/Application Support/com.stockcopilot.desktop/exports/rule-signals/rule-signals-latest.json",
      ),
    );
    assert.equal(bodyNode.getBoundingClientRect().top, bodyTopBefore);
    assert.equal(exportButton.getBoundingClientRect().top, buttonTopBefore);
    w.cleanup();

    const failView = w.mountExport("err");
    await openRules(w, failView);
    await w.waitText(failView, "평가용 기록 내보내기");
    const liveBeforeErr = exportLiveRegion(
      failView,
      "매주 자동으로 최신 기록을 저장해요",
    );
    w.click(failView.getByRole("button", { name: "평가용 기록 내보내기" }));
    await w.waitText(failView, "평가용 기록을 내보내지 못했어요");
    const liveAfterErr = exportLiveRegion(
      failView,
      "평가용 기록을 내보내지 못했어요",
    );
    assert.equal(liveAfterErr, liveBeforeErr);
    assert.equal(w.calls.exported, 1);
    w.cleanup();

    const rejectView = w.mountExport("reject");
    await openRules(w, rejectView);
    await w.waitText(rejectView, "평가용 기록 내보내기");
    const liveBeforeReject = exportLiveRegion(
      rejectView,
      "매주 자동으로 최신 기록을 저장해요",
    );
    w.click(rejectView.getByRole("button", { name: "평가용 기록 내보내기" }));
    await w.waitText(rejectView, "평가용 기록을 내보내지 못했어요");
    const liveAfterReject = exportLiveRegion(
      rejectView,
      "평가용 기록을 내보내지 못했어요",
    );
    assert.equal(liveAfterReject, liveBeforeReject);
    assert.equal(w.calls.exported, 1);
    w.cleanup();
  } finally {
    bundle.close();
  }
});
