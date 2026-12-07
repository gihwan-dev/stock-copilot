import assert from "node:assert/strict";
import test from "node:test";
import { fixtureSource } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

test("N-21 important disclosure card shows loading, empty, error and ready states from the core IPC", async () => {
  const bundle = await screenDom(`
    import { createElement as h } from "react";
    import { render, fireEvent, cleanup, waitFor } from "@testing-library/react";
    import { clearMocks } from "@tauri-apps/api/mocks";
    import { App } from APP_ENTRY;
    import { createAppQueryClient } from QUERY_ENTRY;
    import { getImportantDisclosures } from IPC_ENTRY;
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
    window.opened = [];
    window.mount = (importantDisclosures, wire) => {
      mockCommands({
        appVersion: () => responses.appVersion,
        openExternal: ({request}) => { window.opened.push(request.url); return {status:"opened"}; },
        getImportantDisclosures: () =>
          typeof wire === "function" ? wire() : (wire ?? responses.getImportantDisclosures),
      });
      return render(
        h(App, {
          initialPath: "/",
          queryClient: createAppQueryClient(),
          sources: fx.sources({ importantDisclosures }),
        }),
      );
    };
    window.emit = (kind) => events.uiEvent.emit(kind);
    window.ipc = getImportantDisclosures;
    window.scenarios = {
      loading: fx.never,
      noData: () => fx.fail("no-data"),
      error: () => fx.fail("retryable"),
    };
    window.recorded = responses.getImportantDisclosures;
  `);
  try {
    const w = bundle.open();
    const card = (symbol, level, at) => ({
      url: "https://kind.krx.co.kr/d/" + symbol,
      symbol,
      name: symbol === "000660" ? "예시하이닉스" : "예시전자",
      title: symbol === "000660" ? "매매거래정지" : "유상증자결정",
      level,
      recorded_at: at,
    });

    const loading = w.mount(w.scenarios.loading);
    await w.waitText(loading, "중요 공시");
    assert.equal(
      (loading.container.textContent ?? "").includes("중요 공시가 없어요"),
      false,
    );
    w.cleanup();

    for (const [source, wire] of [
      [w.scenarios.noData, undefined],
      [w.ipc, w.recorded],
    ]) {
      const empty = w.mount(source, wire);
      await w.waitText(empty, "최근 하루 동안 중요 공시가 없어요");
      w.cleanup();
    }

    const failed = w.mount(w.scenarios.error);
    await w.waitText(failed, "중요 공시를 불러오지 못했어요");
    assert.ok(failed.getByRole("button", { name: "다시 시도" }));
    w.cleanup();

    const invalid = w.mount(w.ipc, {
      cards: [
        {
          ...card("005930", "high", "2026-12-09T20:59:00+09:00"),
          level: "normal",
        },
      ],
    });
    await w.waitText(invalid, "중요 공시를 불러오지 못했어요");
    w.cleanup();

    const ready = w.mount(w.ipc, {
      cards: [
        card("000660", "urgent", "2026-12-09T20:50:00+09:00"),
        card("005930", "high", "2026-12-09T20:59:00+09:00"),
      ],
    });
    const text = await w.waitText(ready, "매매거래정지");
    assert.ok(text.includes("예시하이닉스"));
    assert.ok(text.includes("긴급"));
    assert.ok(text.includes("유상증자결정"));
    assert.ok(text.includes("높음"));
    assert.ok(text.indexOf("매매거래정지") < text.indexOf("유상증자결정"));
    const links = ready.getAllByRole("button", { name: "공시 원문 열기" });
    assert.equal(links.length, 2);
    w.click(links[0]);
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.deepEqual([...w.opened], ["https://kind.krx.co.kr/d/000660"]);
    w.cleanup();

    let synced = false;
    const later = w.mount(w.ipc, () =>
      synced
        ? { cards: [card("005930", "urgent", "2026-12-09T21:05:00+09:00")] }
        : w.recorded,
    );
    await w.waitText(later, "최근 하루 동안 중요 공시가 없어요");
    synced = true;
    await w.emit("PortfolioSyncRecorded");
    await w.waitText(later, "유상증자결정");
    w.cleanup();
    w.clearMocks();
  } finally {
    await bundle.close();
  }
});
