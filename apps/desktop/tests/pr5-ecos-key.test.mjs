import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { fakeSource } from "./front2-fake.mjs";
import { screenDom } from "./screen-dom.mjs";
import { openAdvancedSource } from "./settings-advanced.mjs";

let bundle;

before(async () => {
  bundle = await screenDom(`
    import { createElement as h } from "react";
    import { render, fireEvent, waitFor, cleanup } from "@testing-library/react";
    import { App } from APP_ENTRY;
    import { createAppQueryClient } from QUERY_ENTRY;
    import { mockCommands } from MOCK_IPC_ENTRY;
    import { responses } from RESPONSES_ENTRY;
    ${fakeSource}
    ${openAdvancedSource}
    window.cleanup = cleanup;
    window.waitFor = waitFor;
    window.fireEvent = fireEvent;
    window.ecosServer = (result) => {
      let server = {
        ...data.news,
        keys: { dart: "set", fred: "set", ecos: "unset" },
        checks: { dart: null, fred: null, ecos: null },
      };
      const stamp = "2026-12-06T15:10:00+09:00";
      return window.makeFake({
        newsSettings: () => decode(server, news.newsSettingsSchema),
        setOptionalKey: (key) => {
          server = {
            ...server,
            keys: { ...server.keys, [key]: "set" },
            checks: { ...server.checks, [key]: null },
          };
          return decode(server, news.newsSettingsSchema);
        },
        checkOptionalKey: (key) => {
          server = {
            ...server,
            checks: {
              ...server.checks,
              [key]: { result, checked_at: stamp },
            },
          };
          return decode(server, news.newsSettingsSchema);
        },
      });
    };
    window.mount = (fake) => {
      mockCommands({ appVersion: () => responses.appVersion });
      const client = createAppQueryClient();
      window.openAdvanced();
      const view = render(h(App, { initialPath: "/settings", queryClient: client, settingsClient: fake }));
      return { view, client };
    };
  `);
});

after(() => bundle.close());

const FAKE_ECOS = "fake-ecos-value-0009";

const until = async (w, phrase) =>
  w.waitFor(() => {
    if (!w.document.body.textContent.includes(phrase))
      throw new Error(`waiting for ${phrase}`);
  });

const calls = (w, name) => w.fakeCalls.filter((call) => call.name === name);

const input = (w, label) =>
  w.document.body.querySelector(`input[aria-label="${label}"]`);

const keyBlock = (w, label) => {
  const field = input(w, label);
  let block = field.parentElement;
  while (
    block !== null &&
    !Array.from(block.querySelectorAll("button")).some(
      (button) => button.textContent === "저장",
    )
  )
    block = block.parentElement;
  return block;
};

const buttonIn = (block, label) =>
  Array.from(block.querySelectorAll("button")).find(
    (node) => node.textContent === label,
  );

test("PR-5: ECOS optional key row saves, checks, and never leaks secret to DOM or caches", async () => {
  const w = bundle.open();
  const { client } = w.mount(w.ecosServer("confirmed"));
  await until(w, "한국은행 ECOS 키");
  assert.ok(
    w.document.body.textContent.includes(
      "한국은행 ECOS 키가 있으면 국고채 3년·10년 금리, 원/달러 환율, 한국 수출 지표를 직접 받아요.",
    ),
  );
  const ecosField = input(w, "한국은행 ECOS 키");
  assert.equal(ecosField.type, "password");
  w.fireEvent.change(ecosField, { target: { value: FAKE_ECOS } });
  w.fireEvent.click(buttonIn(keyBlock(w, "한국은행 ECOS 키"), "저장"));
  await until(w, "연결 확인됨: 이 키로 응답을 받았어요.");
  const statusRegion = keyBlock(w, "한국은행 ECOS 키").querySelector(
    '[role="status"][aria-live="polite"]',
  );
  assert.ok(statusRegion !== null);
  assert.deepEqual(
    Array.from(calls(w, "setOptionalKey"), (call) =>
      JSON.parse(call.args).slice(0, 2),
    ),
    [["ecos", FAKE_ECOS]],
  );
  assert.deepEqual(
    Array.from(calls(w, "checkOptionalKey"), (call) => JSON.parse(call.args)),
    [["ecos"]],
  );
  assert.equal(input(w, "한국은행 ECOS 키").value, "");
  assert.ok(!w.document.body.innerHTML.includes(FAKE_ECOS));
  const cached = JSON.stringify([
    client
      .getQueryCache()
      .getAll()
      .map((q) => q.state),
    client
      .getMutationCache()
      .getAll()
      .map((m) => m.state),
  ]);
  assert.ok(!cached.includes(FAKE_ECOS));
  w.cleanup();
});
