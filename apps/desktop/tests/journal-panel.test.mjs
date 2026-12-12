import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";

const panelEntry = JSON.stringify(
  join(desktopRoot, "src/features/journal/index.ts"),
);

const mountSource = `
  import { createElement as h } from "react";
  import { QueryClientProvider } from "@tanstack/react-query";
  import { render, fireEvent, waitFor } from "@testing-library/react";
  import { createAppQueryClient } from QUERY_ENTRY;
  import { mockCommands } from MOCK_IPC_ENTRY;
  import { responses } from RESPONSES_ENTRY;
  import { journalClient } from IPC_ENTRY;
  import { JournalPanel } from ${panelEntry};
  window.mockCommands = mockCommands;
  window.responses = responses;
  window.waitFor = waitFor;
  window.fireEvent = fireEvent;
  const mountWith = (client) =>
    render(
      h(QueryClientProvider, { client },
        h(JournalPanel, { client: journalClient })),
    );
  window.mountPanel = () => mountWith(createAppQueryClient());
  window.sharedClient = () => {
    const client = createAppQueryClient();
    const mount = () => mountWith(client);
    mount.client = client;
    return mount;
  };
`;

const note = "채팅에서 부탁하면 AI가 이 일지를 읽고 글 아래에 리뷰를 달아요.";
const saveFailed = "저장하지 못했어요. 적은 글은 그대로 두었어요.";
const tooLong = "한 번에 4,000자까지 적을 수 있어요. 나눠서 적어 주세요.";
const emptyTitle = "아직 적은 일지가 없어요";
const errorTitle = "일지를 불러오지 못했어요";

const until = async (w, check, label) =>
  w.waitFor(() => {
    if (!check()) throw new Error(`waiting for ${label}`);
  });

const buttonNamed = (view, name) =>
  Array.from(view.container.querySelectorAll("button")).find(
    (b) => b.textContent === name,
  );

const has = (view, fragment) => view.container.textContent.includes(fragment);

const save = (w, view, text) => {
  const box = view.container.querySelector("textarea");
  w.fireEvent.change(box, { target: { value: text } });
  w.fireEvent.click(buttonNamed(view, "저장"));
};

const emptyJournal = { as_of: "2026-12-11T21:40:00+09:00", days: [] };

test("saved notes show grouped by day with the as-of time and the guidance line", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => w.responses.getJournal });
    const view = w.mountPanel();
    await until(w, () => has(view, "배당락일이 다가오는"), "entries");
    assert.ok(has(view, "실적 발표 전까지는 더 사지 않는다."));
    assert.ok(has(view, "마지막 기록"));
    assert.ok(has(view, note));
    assert.ok(!has(view, emptyTitle));
    const text = view.container.textContent;
    assert.ok(
      text.indexOf("환율이 올라") < text.indexOf("배당락일이"),
      "newest day first",
    );
  } finally {
    bundle.close();
  }
});

test("an empty journal invites the first note under the composer", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => emptyJournal });
    const view = w.mountPanel();
    await until(w, () => has(view, emptyTitle), "empty state");
    assert.ok(view.container.querySelector("textarea"));
    assert.ok(has(view, note));
  } finally {
    bundle.close();
  }
});

test("a failed load offers a retry that reads the journal again", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    let reads = 0;
    w.mockCommands({
      getJournal: () => {
        reads += 1;
        if (reads === 1) throw { kind: "retryable" };
        return w.responses.getJournal;
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, errorTitle), "error state");
    w.fireEvent.click(buttonNamed(view, "일지 다시 불러오기"));
    await until(w, () => has(view, "배당락일이 다가오는"), "entries");
    assert.equal(reads, 2);
  } finally {
    bundle.close();
  }
});

test("a saved note is sent as written, the journal reloads and the composer clears", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const sent = [];
    let saved = false;
    w.mockCommands({
      getJournal: () => (saved ? w.responses.getJournal : emptyJournal),
      addJournalEntry: ({ request }) => {
        sent.push(request.text);
        saved = true;
        return w.responses.addJournalEntry;
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, emptyTitle), "empty state");
    save(w, view, "첫 줄\n둘째 줄");
    await until(w, () => has(view, "배당락일이 다가오는"), "reloaded");
    assert.deepEqual(sent, ["첫 줄\n둘째 줄"]);
    assert.equal(view.container.querySelector("textarea").value, "");
    assert.ok(has(view, note));
  } finally {
    bundle.close();
  }
});

test("a failed save keeps the text and swaps the guidance line for the reason", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getJournal: () => emptyJournal,
      addJournalEntry: () => {
        throw { kind: "retryable" };
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, emptyTitle), "empty state");
    const status = Array.from(
      view.container.querySelectorAll('[aria-live="polite"]'),
    ).find((node) => node.textContent === note);
    assert.ok(status, "the guidance line is a polite live region");
    save(w, view, "오늘은 관망한다.");
    await until(w, () => has(view, saveFailed), "save failure");
    assert.ok(!has(view, note));
    assert.equal(
      view.container.querySelector("textarea").value,
      "오늘은 관망한다.",
    );
    assert.equal(status.textContent, saveFailed, "same line, no new row");
  } finally {
    bundle.close();
  }
});

test("a note the app rejects as too long says how to fix it", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getJournal: () => emptyJournal,
      addJournalEntry: () => {
        throw { kind: "user-fixable" };
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, emptyTitle), "empty state");
    save(w, view, "길게 적은 글");
    await until(w, () => has(view, tooLong), "too long");
    assert.equal(
      view.container.querySelector("textarea").value,
      "길게 적은 글",
    );
  } finally {
    bundle.close();
  }
});

test("a draft survives leaving the panel and coming back", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => emptyJournal });
    const mount = w.sharedClient();
    const first = mount();
    await until(w, () => has(first, emptyTitle), "empty state");
    w.fireEvent.change(first.container.querySelector("textarea"), {
      target: { value: "쓰다 만 생각" },
    });
    first.unmount();
    const second = mount();
    await until(w, () => has(second, emptyTitle), "empty state again");
    assert.equal(
      second.container.querySelector("textarea").value,
      "쓰다 만 생각",
    );
  } finally {
    bundle.close();
  }
});

for (const timing of ["before", "after"])
  test(`a save that fails after the panel closes puts the text back (reopened ${timing} the failure)`, async () => {
    const bundle = await screenDom(mountSource);
    try {
      const w = bundle.open();
      let fail;
      w.mockCommands({
        getJournal: () => emptyJournal,
        addJournalEntry: () =>
          new Promise((_resolve, reject) => {
            fail = () => reject({ kind: "retryable" });
          }),
      });
      const mount = w.sharedClient();
      const first = mount();
      await until(w, () => has(first, emptyTitle), "empty state");
      save(w, first, "닫힌 뒤 실패한 글");
      await until(w, () => typeof fail === "function", "save in flight");
      first.unmount();
      if (timing === "after") fail();
      const second = mount();
      await until(w, () => has(second, emptyTitle), "reopened");
      if (timing === "before") fail();
      await until(
        w,
        () =>
          second.container.querySelector("textarea")?.value ===
          "닫힌 뒤 실패한 글",
        "restored draft",
      );
    } finally {
      bundle.close();
    }
  });

test("a save that lands after the panel closes shows on return", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    let finish;
    let saved = false;
    w.mockCommands({
      getJournal: () => (saved ? w.responses.getJournal : emptyJournal),
      addJournalEntry: () =>
        new Promise((resolve) => {
          finish = () => {
            saved = true;
            resolve(w.responses.addJournalEntry);
          };
        }),
    });
    const mount = w.sharedClient();
    const first = mount();
    await until(w, () => has(first, emptyTitle), "empty state");
    save(w, first, "닫힌 뒤 저장된 글");
    await until(w, () => typeof finish === "function", "save in flight");
    first.unmount();
    finish();
    const second = mount();
    await until(w, () => has(second, "배당락일이 다가오는"), "reloaded");
    assert.equal(second.container.querySelector("textarea").value, "");
  } finally {
    bundle.close();
  }
});

test("refreshing every screen's data keeps the draft, open or closed", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => emptyJournal });
    const mount = w.sharedClient();
    const first = mount();
    await until(w, () => has(first, emptyTitle), "empty state");
    w.fireEvent.change(first.container.querySelector("textarea"), {
      target: { value: "열린 채 새로 고침" },
    });
    await mount.client.invalidateQueries();
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(
      first.container.querySelector("textarea").value,
      "열린 채 새로 고침",
    );
    w.fireEvent.change(first.container.querySelector("textarea"), {
      target: { value: "닫은 뒤 새로 고침" },
    });
    first.unmount();
    await mount.client.invalidateQueries();
    const second = mount();
    await until(w, () => has(second, emptyTitle), "reopened");
    await new Promise((resolve) => setTimeout(resolve, 50));
    assert.equal(
      second.container.querySelector("textarea").value,
      "닫은 뒤 새로 고침",
    );
  } finally {
    bundle.close();
  }
});
