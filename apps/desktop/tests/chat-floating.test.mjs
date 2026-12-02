import assert from "node:assert/strict";
import test from "node:test";
import { chatThreads } from "../../../harness/screen-audit/chat-threads.mjs";
import { fixtureSource } from "./screen-fixtures.mjs";
import { screenDom } from "./screen-dom.mjs";

const source = `
  import { createElement as h } from "react";
  import { render, fireEvent, waitFor, cleanup } from "@testing-library/react";
  import { App } from APP_ENTRY;
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands } from MOCK_IPC_ENTRY;
  import { responses } from RESPONSES_ENTRY;
  ${fixtureSource}
  Object.assign(window, {
    waitFor, fireEvent, cleanup,
    mount: (path, commands) => {
      mockCommands({ appVersion: () => responses.appVersion, ...commands });
      return render(h(App, {
        initialPath: path,
        queryClient: createAppQueryClient(),
        sources: fx.sources({}),
      }));
    },
  });
`;

const panelOf = (view) =>
  [...view.container.querySelectorAll('aside[aria-label="AI 채팅"]')].at(-1);
const boxOf = (view) => panelOf(view)?.querySelector("textarea");
const button = (root, label) =>
  [...root.querySelectorAll("button")].find(
    (item) =>
      item.textContent.trim() === label ||
      item.getAttribute("aria-label") === label,
  );
const dropText = (w, target, text) =>
  w.fireEvent.drop(target, {
    dataTransfer: { types: ["text/plain"], getData: () => text },
  });
const chips = (view) =>
  [...panelOf(view).querySelectorAll("button")].filter(
    (item) => item.getAttribute("aria-label") === "인용 지우기",
  ).length;

test("the panel opened by the chat route keeps its draft and quotes after leaving the route", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const view = w.mount(
      "/chat",
      chatThreads(() => Promise.resolve(), []),
    );
    await w.waitFor(() => assert.ok(boxOf(view)));
    w.fireEvent.change(boxOf(view), { target: { value: "route-draft" } });
    dropText(w, panelOf(view), "예시전자 005930");
    await w.waitFor(() => assert.equal(chips(view), 1));
    w.fireEvent.click(button(view.container, "브리핑"));
    await w.waitFor(() =>
      assert.equal(
        button(view.container, "브리핑").getAttribute("aria-pressed"),
        "true",
      ),
    );
    assert.equal(boxOf(view)?.value, "route-draft");
    assert.equal(chips(view), 1);
    assert.deepEqual(
      [
        ...view.container.querySelectorAll(
          'nav[aria-label="화면 이동"] button',
        ),
      ].map((item) => item.getAttribute("aria-label") ?? item.textContent),
      ["대시보드", "브리핑", "설정"],
    );
  } finally {
    bundle.close();
  }
});

test("quotes stay when sending is refused and clear once a send is accepted", async () => {
  const bundle = await screenDom(source);
  try {
    const w = bundle.open();
    const commands = chatThreads(() => Promise.resolve(), []);
    const sent = [];
    let refuse = true;
    const view = w.mount("/", {
      ...commands,
      sendChatMessage: (payload) => {
        sent.push(payload.request);
        if (refuse) throw { kind: "user-fixable" };
        return commands.sendChatMessage(payload);
      },
    });
    const launcher = await w.waitFor(() => {
      const found = view.container.querySelector("[data-chat-launcher]");
      assert.ok(found);
      return found;
    });
    dropText(w, launcher, "예시전자 005930");
    await w.waitFor(() => assert.ok(boxOf(view)));
    await w.waitFor(() => assert.equal(chips(view), 1));
    dropText(w, panelOf(view), "--flexlayout--");
    assert.equal(chips(view), 1);
    const send = (value) => {
      w.fireEvent.change(boxOf(view), { target: { value } });
      w.fireEvent.click(button(panelOf(view), "보내기"));
    };
    send("refused-question");
    await w.waitFor(() => assert.equal(sent.length, 1));
    assert.equal(sent[0].context.quotes.length, 1);
    assert.equal(sent[0].context.quotes[0].text, "예시전자 005930");
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(chips(view), 1);
    refuse = false;
    await w.waitFor(() => assert.equal(boxOf(view).readOnly, false));
    send("accepted-question");
    await w.waitFor(() => assert.equal(sent.length, 2));
    assert.equal(sent[1].context.quotes.length, 1);
    await w.waitFor(() => assert.equal(chips(view), 0));
  } finally {
    bundle.close();
  }
});
