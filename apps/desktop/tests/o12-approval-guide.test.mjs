import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { desktopRoot } from "./paths.mjs";
import { fixtureSource, waitForText } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

const panelEntry = JSON.stringify(
  join(desktopRoot, "src/features/chat/index.ts"),
);

const appSource = `
  import { createElement as h } from "react";
  import { render, fireEvent, cleanup, waitFor } from "@testing-library/react";
  import { App } from APP_ENTRY;
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands, events } from MOCK_IPC_ENTRY;
  import { responses } from RESPONSES_ENTRY;
  import { showSignalCards } from PLATFORM_ENTRY;
  ${fixtureSource}
  ${waitForText}
  window.cleanup = cleanup;
  window.waitFor = waitFor;
  window.click = (element) => fireEvent.click(element);
  window.emitCore = (payload) => events.uiEvent.emit(payload);
  window.showSignalCards = showSignalCards;

  const card = (id, name, proposal) => ({
    id: fx.id(id),
    name: fx.free(name),
    ticker: fx.ticker("005930"),
    direction: "buy",
    market: "open",
    orderSwitch: "on",
    proposal: fx.id(proposal),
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
  });

  window.calls = { approval: [] };
  window.mount = (initialPath) => {
    window.calls = { approval: [] };
    mockCommands({ appVersion: () => responses.appVersion });
    return render(
      h(App, {
        initialPath,
        queryClient: createAppQueryClient(),
        sources: fx.sources({
          signals: () =>
            fx.ok({
              cards: [
                card("card-1", "예시전자", "proposal-1"),
                card("card-2", "샘플화학", "proposal-2"),
              ],
            }),
          requestOrderApproval: (...args) => {
            window.calls.approval.push(args);
            return fx.ok("requested");
          },
        }),
      }),
    );
  };
`;

const lit = (view) =>
  Array.from(view.container.querySelectorAll("[data-spotlight]"));

const until = async (w, check, label) =>
  w.waitFor(
    () => {
      if (!check()) throw new Error(`waiting for ${label}`);
    },
    { timeout: 6000 },
  );

test("O-12: an AI approval request lights only the matching signal card, then the light goes out", async () => {
  const bundle = await screenDom(appSource);
  try {
    const w = bundle.open();
    const view = w.mount("/");
    await w.waitText(view, "샘플화학");
    assert.equal(lit(view).length, 0);
    await w.emitCore({ AiApprovalRequested: "proposal-9" });
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(lit(view).length, 0);
    await w.emitCore({ AiApprovalRequested: "proposal-2" });
    await until(w, () => lit(view).length === 1, "spotlight");
    const [spot] = lit(view);
    assert.ok(spot.textContent.includes("샘플화학"));
    assert.ok(!spot.textContent.includes("예시전자"));
    await until(w, () => lit(view).length === 0, "spotlight to fade");
    assert.equal(w.calls.approval.length, 0);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("O-12: a request made while the signal cards are out of sight lights its card once the user goes to see them", async () => {
  const bundle = await screenDom(appSource);
  try {
    const w = bundle.open();
    const view = w.mount("/settings");
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.ok(!(view.container.textContent ?? "").includes("예시전자"));
    await w.emitCore({ AiApprovalRequested: "proposal-1" });
    await new Promise((resolve) => setTimeout(resolve, 50));
    w.showSignalCards();
    await w.waitText(view, "예시전자");
    await until(w, () => lit(view).length === 1, "spotlight after showing");
    assert.ok(lit(view)[0].textContent.includes("예시전자"));
    await until(w, () => lit(view).length === 0, "spotlight to fade");
    assert.equal(w.calls.approval.length, 0);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

const panelSource = `
  import { createElement as h } from "react";
  import { QueryClientProvider } from "@tanstack/react-query";
  import { render, fireEvent, waitFor, cleanup } from "@testing-library/react";
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands } from MOCK_IPC_ENTRY;
  import { ChatPanel } from ${panelEntry};
  window.cleanup = cleanup;
  window.mockCommands = mockCommands;
  window.waitFor = waitFor;
  window.fireEvent = fireEvent;
  window.shown = 0;
  document.addEventListener("stock-copilot:show-signals", () => {
    window.shown += 1;
  });
  window.mountPanel = () =>
    render(
      h(QueryClientProvider, { client: createAppQueryClient() },
        h(ChatPanel, { context: undefined })),
    );
`;

const approvalAnswer = (request, onChunk, status) => {
  const send = (sequence, chunk) =>
    onChunk.onmessage({ sequence, turn_id: request.turn_id, chunk });
  send(1, {
    ToolCallStarted: {
      server: "stock-copilot",
      tool: "app_request_order_approval",
    },
  });
  send(2, {
    ToolCallFinished: {
      server: "stock-copilot",
      tool: "app_request_order_approval",
      status,
    },
  });
  send(3, { TextDelta: { text: "신호 카드에서 확인해 주세요" } });
  send(4, {
    Done: {
      session_id: request.session_id,
      turn_id: request.turn_id,
      run_id: request.run_id,
      mode: "FreshAnalysis",
      actual_model: null,
      first_token_latency_ms: 10,
      finished_at_unix_seconds: "1",
    },
  });
  return {
    session_id: request.session_id,
    turn_id: request.turn_id,
    run_id: request.run_id,
    status: "Completed",
    mode: "FreshAnalysis",
    actual_model: null,
    first_token_latency_ms: null,
    resets_at_unix_seconds: null,
    failure_reason: null,
  };
};

const ask = async (status) => {
  const bundle = await screenDom(panelSource);
  const w = bundle.open();
  w.mockCommands({
    getChatHistory: () => ({
      session_id: "main-chat",
      entries: [],
      active_turn: null,
    }),
    sendChatMessage: ({ request, onChunk }) =>
      approvalAnswer(request, onChunk, status),
  });
  const view = w.mountPanel();
  await until(
    w,
    () => view.container.textContent.includes("무엇이든 물어보세요"),
    "empty state",
  );
  const box = view.container.querySelector("textarea");
  w.fireEvent.change(box, { target: { value: "삼성전자 사도 될까?" } });
  w.fireEvent.click(
    Array.from(view.container.querySelectorAll("button")).find(
      (b) => b.textContent === "보내기",
    ),
  );
  await until(
    w,
    () => view.container.textContent.includes("신호 카드에서 확인해 주세요"),
    "reply",
  );
  return { bundle, w, view };
};

const showButton = (view) =>
  Array.from(view.container.querySelectorAll("button")).find(
    (b) => b.textContent === "신호 카드 보기",
  );

test("O-12: a successful approval request in chat offers to show the signal cards", async () => {
  const { bundle, w, view } = await ask("Succeeded");
  try {
    const button = showButton(view);
    assert.ok(button);
    assert.equal(
      Array.from(view.container.querySelectorAll("button")).find(
        (b) => b.textContent === "주문" || b.textContent === "주문 승인",
      ),
      undefined,
    );
    w.fireEvent.click(button);
    assert.equal(w.shown, 1);
    w.cleanup();
  } finally {
    bundle.close();
  }
});

test("O-12: a rejected approval request in chat leaves no way to the signal cards", async () => {
  const { bundle, w, view } = await ask("Failed");
  try {
    assert.equal(showButton(view), undefined);
    w.cleanup();
  } finally {
    bundle.close();
  }
});
