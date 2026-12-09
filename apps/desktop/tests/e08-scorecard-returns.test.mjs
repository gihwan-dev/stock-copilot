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

  const makeCombo = (id, model, opts) => ({
    id: fx.id(id),
    model: fx.free(model),
    horizon: fx.free("며칠"),
    judged: fx.dec(opts.judged),
    verdict: opts.verdict,
    brier: opts.verdict === "ready" ? fx.dec("0.214") : undefined,
    bins: [],
    signalReturn: opts.signalReturn ? fx.pct(opts.signalReturn) : undefined,
    benchmarkReturn: opts.benchmarkReturn ? fx.pct(opts.benchmarkReturn) : undefined,
    intervalLow: opts.intervalLow ? fx.pct(opts.intervalLow) : undefined,
    intervalHigh: opts.intervalHigh ? fx.pct(opts.intervalHigh) : undefined,
    intervalEdge: opts.intervalEdge,
    comparisons: fx.dec("2"),
  });

  window.mount = (combinations) => {
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath: "/",
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          scorecard: () => fx.ok({ combinations }),
        }),
      }),
    );
  };
  window.cases = {
    unconfirmed: () => [
      makeCombo("c-unconfirmed", "모델-미확인", {
        judged: "31",
        verdict: "ready",
        signalReturn: "4.2",
        benchmarkReturn: "1.5",
        intervalLow: "-0.8",
        intervalHigh: "5.6",
        intervalEdge: "unconfirmed",
      }),
    ],
    positive: () => [
      makeCombo("c-positive", "모델-우위", {
        judged: "35",
        verdict: "ready",
        signalReturn: "6.4",
        benchmarkReturn: "1.2",
        intervalLow: "1.5",
        intervalHigh: "7.8",
        intervalEdge: "positive",
      }),
    ],
    singleCluster: () => [
      makeCombo("c-single", "모델-단일일", {
        judged: "30",
        verdict: "ready",
        signalReturn: "4.2",
        benchmarkReturn: "1.5",
      }),
    ],
  };
`;

const openScorecard = async (w, view) => {
  await w.waitText(view, "성적표");
  w.click(view.getByRole("button", { name: "성적표" }));
};

test("CombinationView DOM renders 95% excess return interval, unconfirmed badge, and single not-yet text without tilde", async () => {
  const bundle = await screenDom(bundleSource);
  try {
    const w = bundle.open();

    const unconfirmed = w.mount(w.cases.unconfirmed());
    await openScorecard(w, unconfirmed);
    const unconfirmedText = await w.waitText(unconfirmed, "모델-미확인");
    assert.ok(unconfirmedText.includes("초과수익률 95% 신뢰구간"));
    assert.ok(unconfirmedText.includes("\u22120.8%"));
    assert.ok(unconfirmedText.includes("~"));
    assert.ok(unconfirmedText.includes("5.6%"));
    assert.ok(unconfirmedText.includes("우위 확인 안 됨"));
    assert.equal(unconfirmedText.includes("아직 계산되지 않았어요"), false);
    w.cleanup();

    const positive = w.mount(w.cases.positive());
    await openScorecard(w, positive);
    const positiveText = await w.waitText(positive, "모델-우위");
    assert.ok(positiveText.includes("1.5%"));
    assert.ok(positiveText.includes("~"));
    assert.ok(positiveText.includes("7.8%"));
    assert.equal(positiveText.includes("우위 확인 안 됨"), false);
    w.cleanup();

    const singleCluster = w.mount(w.cases.singleCluster());
    await openScorecard(w, singleCluster);
    const singleText = await w.waitText(singleCluster, "모델-단일일");
    assert.ok(singleText.includes("4.2%"));
    assert.ok(singleText.includes("1.5%"));
    assert.equal(singleText.split("아직 계산되지 않았어요").length - 1, 1);
    assert.equal(singleText.includes("~"), false);
    assert.equal(singleText.includes("우위 확인 안 됨"), false);
    w.cleanup();
  } finally {
    bundle.close();
  }
});
