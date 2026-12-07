import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";

const panelEntry = JSON.stringify(
  join(desktopRoot, "src/features/chat/index.ts"),
);

const emptyHistory = {
  session_id: "main-chat",
  entries: [],
  active_turn: null,
};

const turnResponse = (request, status, reason) => ({
  session_id: request.session_id,
  turn_id: request.turn_id,
  run_id: request.run_id,
  status,
  mode: "FreshAnalysis",
  actual_model: null,
  first_token_latency_ms: null,
  resets_at_unix_seconds: null,
  failure_reason: reason,
});

const mountSource = `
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
  window.mountPanel = () =>
    render(
      h(QueryClientProvider, { client: createAppQueryClient() },
        h(ChatPanel, { context: undefined })),
    );
`;

const until = async (w, check, label) =>
  w.waitFor(() => {
    if (!check()) throw new Error(`waiting for ${label}`);
  });

const buttonNamed = (view, name) =>
  Array.from(view.container.querySelectorAll("button")).find(
    (b) => b.textContent === name,
  );

const send = (w, view, text) => {
  const box = view.container.querySelector("textarea");
  w.fireEvent.change(box, { target: { value: text } });
  w.fireEvent.click(buttonNamed(view, "보내기"));
};

const resendLabel = "같은 질문 다시 보내기";

test("a reply that could not be made offers to send the same question again", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const requests = [];
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request }) => {
        requests.push(request);
        return requests.length === 1
          ? turnResponse(request, "Failed", "InvalidResponse")
          : turnResponse(request, "Completed", null);
      },
    });
    const view = w.mountPanel();
    await until(w, () => view.container.querySelector("textarea"), "input");
    send(w, view, "지니언스 많이 올랐나?");
    await until(w, () => buttonNamed(view, resendLabel), "resend button");
    assert.ok(view.container.textContent.includes("답을 만들지 못했어요."));
    w.fireEvent.click(buttonNamed(view, resendLabel));
    await until(w, () => requests.length === 2, "second send");
    assert.equal(requests[1].message, requests[0].message);
    assert.notEqual(requests[1].turn_id, requests[0].turn_id);
    await until(w, () => !buttonNamed(view, resendLabel), "button gone");
  } finally {
    bundle.close();
  }
});

test("the resend button appearing keeps earlier replies expanded", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    let sent = 0;
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        sent += 1;
        if (sent === 2)
          return turnResponse(request, "Failed", "InvalidResponse");
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            TextDelta: {
              text: "One. Two. Three. Four. Five. Six.",
            },
          },
        });
        return turnResponse(request, "Completed", null);
      },
    });
    const view = w.mountPanel();
    await until(w, () => view.container.querySelector("textarea"), "input");
    send(w, view, "첫 질문");
    await until(w, () => buttonNamed(view, "자세히"), "fold button");
    w.fireEvent.click(buttonNamed(view, "자세히"));
    await until(w, () => buttonNamed(view, "접기"), "expanded");
    send(w, view, "둘째 질문");
    await until(w, () => buttonNamed(view, resendLabel), "resend button");
    assert.ok(buttonNamed(view, "접기"), "earlier reply stays expanded");
    assert.equal(buttonNamed(view, "자세히"), undefined);
  } finally {
    bundle.close();
  }
});

test("a failed reply that already changed something explains instead of offering a resend", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            ToolCallFinished: {
              server: "stock-copilot",
              tool: "app_add_watchlist",
              status: "Succeeded",
            },
          },
        });
        onChunk.onmessage({
          sequence: 2,
          turn_id: request.turn_id,
          chunk: { Failed: { reason: "InvalidResponse" } },
        });
        return turnResponse(request, "Failed", "InvalidResponse");
      },
    });
    const view = w.mountPanel();
    await until(w, () => view.container.querySelector("textarea"), "input");
    send(w, view, "관심 종목에 넣고 분석해 줘");
    await until(
      w,
      () => view.container.textContent.includes("위 변경은 이미 처리됐어요."),
      "repeat warning",
    );
    assert.equal(buttonNamed(view, resendLabel), undefined);
  } finally {
    bundle.close();
  }
});

test("a login failure keeps its own guidance from the response and from history", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request }) =>
        turnResponse(request, "Failed", "InvalidCredential"),
    });
    const view = w.mountPanel();
    await until(w, () => view.container.querySelector("textarea"), "input");
    send(w, view, "보유 종목 알려 줘");
    await until(
      w,
      () => view.container.textContent.includes("AI 로그인이 필요해요."),
      "credential guidance",
    );
    assert.equal(buttonNamed(view, resendLabel), undefined);
    w.cleanup();
    w.mockCommands({
      getChatHistory: () => ({
        session_id: "main-chat",
        entries: [
          {
            sequence: 1,
            at_unix_seconds: "1",
            turn_id: "old",
            role: "User",
            text: "어제 질문",
            status: null,
            cards: [],
            sources: [],
          },
          {
            sequence: 2,
            at_unix_seconds: "2",
            turn_id: "old",
            role: "Assistant",
            text: "",
            status: "Failed",
            cards: [],
            sources: [],
            failure_reason: "InvalidCredential",
          },
        ],
        active_turn: null,
      }),
    });
    const restored = w.mountPanel();
    await until(
      w,
      () => restored.container.textContent.includes("AI 로그인이 필요해요."),
      "stored reason",
    );
    assert.equal(buttonNamed(restored, resendLabel), undefined);
  } finally {
    bundle.close();
  }
});

test("a change tool that started but never reported its end asks to check instead of offering a resend", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            ToolCallStarted: {
              server: "stock-copilot",
              tool: "app_add_watchlist",
            },
          },
        });
        onChunk.onmessage({
          sequence: 2,
          turn_id: request.turn_id,
          chunk: { Failed: { reason: "InvalidResponse" } },
        });
        return turnResponse(request, "Failed", "InvalidResponse");
      },
    });
    const view = w.mountPanel();
    await until(w, () => view.container.querySelector("textarea"), "input");
    send(w, view, "관심 종목에 넣고 분석해 줘");
    await until(
      w,
      () => view.container.textContent.includes("이미 바뀌었을 수 있으니"),
      "check notice",
    );
    assert.equal(buttonNamed(view, resendLabel), undefined);
    assert.ok(
      !view.container.textContent.includes("위 변경은 이미 처리됐어요."),
    );
  } finally {
    bundle.close();
  }
});

test("update_thesis hides resend on incomplete or completed failed turns while get_thesis keeps it", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            ToolCallStarted: {
              server: "stock-copilot",
              tool: "update_thesis",
            },
          },
        });
        onChunk.onmessage({
          sequence: 2,
          turn_id: request.turn_id,
          chunk: { Failed: { reason: "InvalidResponse" } },
        });
        return turnResponse(request, "Failed", "InvalidResponse");
      },
    });
    const unsureView = w.mountPanel();
    await until(
      w,
      () => unsureView.container.querySelector("textarea"),
      "input",
    );
    send(w, unsureView, "논거 노트 고쳐 줘");
    await until(
      w,
      () =>
        unsureView.container.textContent.includes("이미 바뀌었을 수 있으니"),
      "update_thesis unsure notice",
    );
    assert.equal(buttonNamed(unsureView, resendLabel), undefined);
    assert.ok(
      !unsureView.container.textContent.includes("위 변경은 이미 처리됐어요."),
    );
    w.cleanup();

    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            ToolCallStarted: {
              server: "stock-copilot",
              tool: "update_thesis",
            },
          },
        });
        onChunk.onmessage({
          sequence: 2,
          turn_id: request.turn_id,
          chunk: {
            ToolCallFinished: {
              server: "stock-copilot",
              tool: "update_thesis",
              status: "Succeeded",
            },
          },
        });
        onChunk.onmessage({
          sequence: 3,
          turn_id: request.turn_id,
          chunk: { Failed: { reason: "InvalidResponse" } },
        });
        return turnResponse(request, "Failed", "InvalidResponse");
      },
    });
    const repeatsView = w.mountPanel();
    await until(
      w,
      () => repeatsView.container.querySelector("textarea"),
      "input",
    );
    send(w, repeatsView, "논거 노트 고쳐 줘");
    await until(
      w,
      () =>
        repeatsView.container.textContent.includes(
          "위 변경은 이미 처리됐어요.",
        ),
      "update_thesis repeats notice",
    );
    assert.ok(
      repeatsView.container.textContent.includes("AI가 논거 노트를 바꿨어요."),
    );
    assert.equal(buttonNamed(repeatsView, resendLabel), undefined);
    w.cleanup();

    w.mockCommands({
      getChatHistory: () => emptyHistory,
      sendChatMessage: ({ request, onChunk }) => {
        onChunk.onmessage({
          sequence: 1,
          turn_id: request.turn_id,
          chunk: {
            ToolCallStarted: {
              server: "stock-copilot",
              tool: "get_thesis",
            },
          },
        });
        onChunk.onmessage({
          sequence: 2,
          turn_id: request.turn_id,
          chunk: {
            ToolCallFinished: {
              server: "stock-copilot",
              tool: "get_thesis",
              status: "Succeeded",
            },
          },
        });
        onChunk.onmessage({
          sequence: 3,
          turn_id: request.turn_id,
          chunk: { Failed: { reason: "InvalidResponse" } },
        });
        return turnResponse(request, "Failed", "InvalidResponse");
      },
    });
    const readOnlyView = w.mountPanel();
    await until(
      w,
      () => readOnlyView.container.querySelector("textarea"),
      "input",
    );
    send(w, readOnlyView, "논거 노트 보여 줘");
    await until(
      w,
      () => buttonNamed(readOnlyView, resendLabel),
      "get_thesis resend button",
    );
  } finally {
    bundle.close();
  }
});
