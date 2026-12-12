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
  window.opened = [];
  window.mountPanel = () =>
    render(
      h(QueryClientProvider, { client: createAppQueryClient() },
        h(JournalPanel, {
          client: journalClient,
          onOpenInstrument: (symbol) => window.opened.push(symbol),
        })),
    );
`;

const note = "채팅에서 부탁하면 AI가 이 일지를 읽고 글 아래에 리뷰를 달아요.";
const removeFailed = "글을 지우지 못했어요. 잠시 뒤 다시 지워 주세요.";
const reviewText = "실적 발표 날짜와 지금 비중을 같이 적어 두면";

const until = async (w, check, label) =>
  w.waitFor(() => {
    if (!check()) throw new Error(`waiting for ${label}`);
  });

const has = (view, fragment) => view.container.textContent.includes(fragment);

const buttons = (view, label) =>
  Array.from(view.container.querySelectorAll("button")).filter(
    (b) => b.getAttribute("aria-label") === label || b.textContent === label,
  );

const dialogButton = (view, label) =>
  Array.from(view.baseElement.querySelectorAll("[role='dialog'] button")).find(
    (b) => b.textContent === label,
  );

const dialogOpen = (view) =>
  view.baseElement.querySelector("[role='dialog']") !== null;

const statusLine = (view) =>
  Array.from(view.container.querySelectorAll("[aria-live='polite']")).find(
    (node) => node.textContent === note || node.textContent === removeFailed,
  );

const noteOrder = (journal) =>
  journal.days.flatMap((day) => day.entries.map((entry) => entry.id));

const focused = (w) => w.document.activeElement;

const onlyNote = (journal, id) => ({
  ...journal,
  days: journal.days
    .map((day) => ({
      ...day,
      entries: day.entries.filter((entry) => entry.id === id),
    }))
    .filter((day) => day.entries.length > 0),
});

const withoutNote = (journal, id) => ({
  ...journal,
  days: journal.days
    .map((day) => ({
      ...day,
      entries: day.entries.filter((entry) => entry.id !== id),
    }))
    .filter((day) => day.entries.length > 0),
});

test("an AI review shows under its note with a label and its time, after the note text", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => w.responses.getJournal });
    const view = w.mountPanel();
    await until(w, () => has(view, reviewText), "review");
    const text = view.container.textContent;
    const noteAt = text.indexOf("실적 발표 전까지는 더 사지 않는다.");
    const reviewAt = text.indexOf(reviewText);
    assert.ok(noteAt >= 0 && noteAt < reviewAt, "review follows its note");
    assert.ok(
      reviewAt < text.indexOf("장 초반에 급하게"),
      "review stays inside its own note, before the next day",
    );
    assert.equal(
      (text.match(/AI 리뷰/gu) ?? []).length,
      2,
      "one label per review",
    );
  } finally {
    bundle.close();
  }
});

test("instruments found in a note are listed under it and open the instrument", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => w.responses.getJournal });
    const view = w.mountPanel();
    await until(w, () => has(view, "KODEX 200"), "linked instruments");
    const link = Array.from(view.container.querySelectorAll("button")).find(
      (b) => b.textContent.includes("KODEX 200"),
    );
    assert.ok(link, "linked instrument is pressable");
    w.fireEvent.click(link);
    assert.deepEqual([...w.opened], ["069500"]);
    assert.ok(has(view, "종목"));
  } finally {
    bundle.close();
  }
});

test("removing a note asks first, can be cancelled, then deletes and reloads", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const removed = [];
    w.mockCommands({
      getJournal: () =>
        removed.length === 0
          ? w.responses.getJournal
          : withoutNote(w.responses.getJournal, "4"),
      deleteJournalEntry: ({ request }) => {
        removed.push(request.entry_id);
        return w.responses.deleteJournalEntry;
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, reviewText), "entries");
    const starts = buttons(view, "이 글 지우기");
    assert.equal(starts.length, 4, "one remove control per note");
    w.fireEvent.click(starts[1]);
    await until(w, () => dialogOpen(view), "confirmation");
    assert.ok(view.baseElement.textContent.includes("리뷰도 함께 지워지고"));
    assert.equal(buttons(view, "이 글 지우기").length, 4, "the note row stays");
    w.fireEvent.click(dialogButton(view, "취소"));
    await until(w, () => !dialogOpen(view), "cancelled");
    assert.deepEqual(removed, []);
    w.fireEvent.click(buttons(view, "이 글 지우기")[1]);
    await until(w, () => dialogOpen(view), "confirmation again");
    w.fireEvent.click(dialogButton(view, "지우기"));
    await until(w, () => !has(view, reviewText), "reloaded without the note");
    assert.deepEqual(removed, ["4"]);
    assert.ok(has(view, "환율이 올라"));
    assert.equal(statusLine(view)?.textContent, note);
    const order = noteOrder(w.responses.getJournal);
    assert.equal(order[1], "4");
    await until(
      w,
      () => focused(w)?.id === `journal-${order[2]}`,
      "focus on the next note",
    );
  } finally {
    bundle.close();
  }
});

test("each remove control is described by its note's time", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({ getJournal: () => w.responses.getJournal });
    const view = w.mountPanel();
    await until(w, () => has(view, reviewText), "entries");
    const described = buttons(view, "이 글 지우기").map((b) => {
      const id = b.getAttribute("aria-describedby");
      return id === null
        ? ""
        : (w.document.getElementById(id)?.textContent ?? "");
    });
    assert.equal(described.length, 4);
    assert.ok(
      described.every((time) => time.length > 0),
      "every control has a time",
    );
    assert.equal(new Set(described).size, 4, "times tell the notes apart");
  } finally {
    bundle.close();
  }
});

const removeThrough = async (w, view, index) => {
  w.fireEvent.click(buttons(view, "이 글 지우기")[index]);
  await until(w, () => dialogOpen(view), "confirmation");
  w.fireEvent.click(dialogButton(view, "지우기"));
};

test("removing the last note moves focus to the one before it", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const order = noteOrder(w.responses.getJournal);
    const last = order[order.length - 1];
    const removed = [];
    w.mockCommands({
      getJournal: () =>
        removed.length === 0
          ? w.responses.getJournal
          : withoutNote(w.responses.getJournal, last),
      deleteJournalEntry: ({ request }) => {
        removed.push(request.entry_id);
        return w.responses.deleteJournalEntry;
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, reviewText), "entries");
    await removeThrough(w, view, order.length - 1);
    await until(
      w,
      () => focused(w)?.id === `journal-${order[order.length - 2]}`,
      "focus on the note before",
    );
    assert.deepEqual(removed, [last]);
  } finally {
    bundle.close();
  }
});

test("removing the only note moves focus to the composer", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const only = noteOrder(w.responses.getJournal)[0];
    const removed = [];
    w.mockCommands({
      getJournal: () =>
        removed.length === 0
          ? onlyNote(w.responses.getJournal, only)
          : withoutNote(onlyNote(w.responses.getJournal, only), only),
      deleteJournalEntry: ({ request }) => {
        removed.push(request.entry_id);
        return w.responses.deleteJournalEntry;
      },
    });
    const view = w.mountPanel();
    await until(
      w,
      () => buttons(view, "이 글 지우기").length === 1,
      "one note",
    );
    await removeThrough(w, view, 0);
    await until(
      w,
      () => focused(w)?.tagName === "TEXTAREA",
      "focus on the composer",
    );
    assert.deepEqual(removed, [only]);
  } finally {
    bundle.close();
  }
});

test("a failed removal keeps the note and says so beside it", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    let reads = 0;
    w.mockCommands({
      getJournal: () => {
        reads += 1;
        return w.responses.getJournal;
      },
      deleteJournalEntry: () => {
        throw { kind: "retryable" };
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, reviewText), "entries");
    const line = statusLine(view);
    w.fireEvent.click(buttons(view, "이 글 지우기")[0]);
    await until(w, () => dialogOpen(view), "confirmation");
    w.fireEvent.click(dialogButton(view, "지우기"));
    await until(w, () => has(view, removeFailed), "failure line");
    const first = noteOrder(w.responses.getJournal)[0];
    assert.ok(
      w.document
        .getElementById(`journal-${first}`)
        ?.textContent.includes(removeFailed),
      "the failure sits beside the note it is about",
    );
    assert.equal(line?.textContent, note, "the composer line keeps its note");
    assert.ok(has(view, "환율이 올라"));
    assert.equal(reads, 1, "nothing to reload");
  } finally {
    bundle.close();
  }
});
