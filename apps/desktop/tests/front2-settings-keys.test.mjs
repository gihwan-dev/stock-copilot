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
    window.keyServer = (results) => {
      let server = {
        ...data.news,
        keys: { dart: "unset", fred: "unset", ecos: "set" },
        checks: { dart: null, fred: null, ecos: null },
      };
      const held = [];
      const stamp = "2026-12-06T15:10:00+09:00";
      const save = (key) => {
        server = {
          ...server,
          keys: { ...server.keys, [key]: "set" },
          checks: { ...server.checks, [key]: null },
        };
        return decode(server, news.newsSettingsSchema);
      };
      const check = (key) =>
        new Promise((resolve) => {
          held.push({
            key,
            answer: () => {
              server = {
                ...server,
                checks: {
                  ...server.checks,
                  [key]: { result: results[key], checked_at: stamp },
                },
              };
              resolve(decode(server, news.newsSettingsSchema));
            },
          });
        });
      return {
        release: (key) => {
          const index = held.findIndex((entry) => entry.key === key);
          if (index < 0) throw new Error("nothing held for " + key);
          const [entry] = held.splice(index, 1);
          entry.answer();
        },
        heldCount: () => held.length,
        fake: window.makeFake({
          newsSettings: () => decode(server, news.newsSettingsSchema),
          setOptionalKey: (key) => save(key),
          checkOptionalKey: (key) => check(key),
        }),
      };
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

const FAKE_DART = "fake-dart-value-0001";
const FAKE_FRED = "fake-fred-value-0002";

const until = async (w, phrase) =>
  w.waitFor(() => {
    if (!w.document.body.textContent.includes(phrase))
      throw new Error(`waiting for ${phrase}`);
  });

const calls = (w, name) => w.fakeCalls.filter((call) => call.name === name);
const waitFor = (w, check, label) =>
  w.waitFor(() => {
    if (!check()) throw new Error(`waiting for ${label}`);
  });

const input = (w, label) =>
  w.document.body.querySelector(`input[aria-label="${label}"]`);

const keyBlock = (w, label) => {
  const field = input(w, label);
  let node = field;
  while (node !== null && !node.textContent.includes(keyTitle(label)))
    node = node.parentElement;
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

const keyTitle = (label) => label;

const buttonIn = (block, label) =>
  Array.from(block.querySelectorAll("button")).find(
    (node) => node.textContent === label,
  );

test("saving both keys back to back stores both at once, then each key is checked on its own and a late check never hides the other", async () => {
  const w = bundle.open();
  const server = w.keyServer({ dart: "confirmed", fred: "key_rejected" });
  w.mount(server.fake);
  await until(w, "선택 키");
  w.fireEvent.change(input(w, "DART 키"), { target: { value: FAKE_DART } });
  w.fireEvent.change(input(w, "FRED 키"), { target: { value: FAKE_FRED } });
  w.fireEvent.click(buttonIn(keyBlock(w, "DART 키"), "저장"));
  w.fireEvent.click(buttonIn(keyBlock(w, "FRED 키"), "저장"));
  await waitFor(w, () => server.heldCount() === 2, "both checks in flight");
  assert.deepEqual(
    Array.from(calls(w, "setOptionalKey"), (call) =>
      JSON.parse(call.args).slice(0, 2),
    ),
    [
      ["dart", FAKE_DART],
      ["fred", FAKE_FRED],
    ],
    "the FRED save does not wait for the DART check",
  );
  assert.deepEqual(
    Array.from(calls(w, "checkOptionalKey"), (call) => JSON.parse(call.args)),
    [["dart"], ["fred"]],
  );
  await waitFor(
    w,
    () => !w.document.body.textContent.includes("키를 넣으면 켜집니다"),
    "both keys shown as saved while checking",
  );
  assert.ok(
    keyBlock(w, "DART 키").textContent.includes("연결을 확인하는 중이에요."),
  );
  assert.ok(
    keyBlock(w, "FRED 키").textContent.includes("연결을 확인하는 중이에요."),
  );
  server.release("fred");
  await until(w, "연결 실패: 등록되지 않았거나 쓸 수 없는 키예요.");
  server.release("dart");
  await until(w, "연결 확인됨: 이 키로 응답을 받았어요.");
  const dart = keyBlock(w, "DART 키");
  const fred = keyBlock(w, "FRED 키");
  assert.ok(dart.textContent.includes("키가 저장돼 있어요"));
  assert.ok(fred.textContent.includes("키가 저장돼 있어요"));
  assert.ok(dart.textContent.includes("연결 확인됨"));
  assert.ok(!dart.textContent.includes("연결 실패"));
  assert.ok(fred.textContent.includes("연결 실패: 등록되지 않았거나"));
  assert.ok(!fred.textContent.includes("연결 확인됨"));
  assert.ok(dart.textContent.includes("마지막 확인"));
  assert.ok(dart.textContent.includes("2026-12-06 15:10"));
  assert.equal(input(w, "DART 키").value, "");
  assert.equal(input(w, "FRED 키").value, "");
  assert.ok(!w.document.body.innerHTML.includes(FAKE_DART));
  assert.ok(!w.document.body.innerHTML.includes(FAKE_FRED));
  w.cleanup();
});

test("saving one key leaves the other key's typed value and status alone", async () => {
  const w = bundle.open();
  const server = w.keyServer({ dart: "unreachable", fred: "confirmed" });
  w.mount(server.fake);
  await until(w, "선택 키");
  w.fireEvent.change(input(w, "DART 키"), { target: { value: FAKE_DART } });
  w.fireEvent.change(input(w, "FRED 키"), { target: { value: FAKE_FRED } });
  w.fireEvent.click(buttonIn(keyBlock(w, "DART 키"), "저장"));
  await waitFor(w, () => server.heldCount() === 1, "dart check in flight");
  server.release("dart");
  await until(w, "연결 실패: 서버에 닿지 못했어요.");
  assert.equal(input(w, "FRED 키").value, FAKE_FRED);
  assert.ok(
    keyBlock(w, "FRED 키").textContent.includes("키를 넣으면 켜집니다"),
  );
  assert.equal(calls(w, "setOptionalKey").length, 1);
  w.fireEvent.click(buttonIn(keyBlock(w, "FRED 키"), "저장"));
  await waitFor(w, () => server.heldCount() === 1, "fred check in flight");
  server.release("fred");
  await until(w, "연결 확인됨: 이 키로 응답을 받았어요.");
  assert.ok(
    keyBlock(w, "DART 키").textContent.includes(
      "연결 실패: 서버에 닿지 못했어요.",
    ),
  );
  w.cleanup();
});

test("the recheck button checks only its own key and is offered only for a saved key", async () => {
  const w = bundle.open();
  const server = w.keyServer({ dart: "quota_exceeded", fred: "confirmed" });
  w.mount(server.fake);
  await until(w, "선택 키");
  assert.equal(buttonIn(keyBlock(w, "DART 키"), "다시 확인"), undefined);
  w.fireEvent.change(input(w, "DART 키"), { target: { value: FAKE_DART } });
  w.fireEvent.click(buttonIn(keyBlock(w, "DART 키"), "저장"));
  await waitFor(w, () => server.heldCount() === 1, "dart check in flight");
  server.release("dart");
  await until(w, "연결 실패: 오늘 사용 한도를 넘었어요.");
  assert.equal(buttonIn(keyBlock(w, "FRED 키"), "다시 확인"), undefined);
  w.fireEvent.click(buttonIn(keyBlock(w, "DART 키"), "다시 확인"));
  await waitFor(w, () => server.heldCount() === 1, "recheck in flight");
  assert.ok(buttonIn(keyBlock(w, "DART 키"), "다시 확인").disabled);
  assert.deepEqual(
    Array.from(calls(w, "checkOptionalKey"), (call) => JSON.parse(call.args)),
    [["dart"], ["dart"]],
  );
  server.release("dart");
  await waitFor(
    w,
    () => !buttonIn(keyBlock(w, "DART 키"), "다시 확인").disabled,
    "recheck settled",
  );
  w.cleanup();
});
