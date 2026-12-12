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
  window.mountPanel = () =>
    render(
      h(QueryClientProvider, { client: createAppQueryClient() },
        h(JournalPanel, { client: journalClient })),
    );
`;

const label = "다른 AI 도구가 읽는 사본";
const folderNote =
  "날짜별 Markdown 파일로 저장할 때마다 새로 써요. 읽기 전용이에요.";
const openFailed = "폴더를 열지 못했어요. 잠시 뒤 다시 열어 주세요.";
const missing = "사본 위치를 찾지 못했어요.";
const loadingText = "사본 위치 확인 중";

const until = async (w, check, what) =>
  w.waitFor(() => {
    if (!check()) throw new Error(`waiting for ${what}`);
  });

const has = (view, fragment) => view.container.textContent.includes(fragment);

const openButton = (view) =>
  Array.from(view.container.querySelectorAll("button")).find(
    (b) => b.textContent === "폴더 열기",
  );

const boxOf = (node) => {
  const chain = [];
  for (let at = node; at && chain.length < 4; at = at.parentElement) {
    chain.push(`${at.tagName}.${at.className}`);
  }
  return chain;
};

const lineWith = (view, text) =>
  Array.from(view.container.querySelectorAll("p, span")).find(
    (node) => node.textContent === text,
  );

const folderStatus = (view) =>
  Array.from(view.container.querySelectorAll("[aria-live='polite']")).find(
    (node) =>
      node.textContent === folderNote || node.textContent === openFailed,
  );

test("the copy folder shows its path under the notes and opens on press", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    const opened = [];
    w.mockCommands({
      getJournal: () => w.responses.getJournal,
      getJournalFolder: () => w.responses.getJournalFolder,
      openJournalFolder: ({ request }) => {
        opened.push(request.scope);
        return w.responses.openJournalFolder;
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, w.responses.getJournalFolder.path), "path");
    const text = view.container.textContent;
    assert.ok(
      text.indexOf("장 초반에 급하게") < text.indexOf(label),
      "the folder row sits after the notes",
    );
    assert.equal(folderStatus(view)?.textContent, folderNote);
    const button = openButton(view);
    assert.ok(button, "open button is shown");
    assert.equal(button.disabled, false);
    w.fireEvent.click(button);
    await until(w, () => opened.length === 1, "open request");
    assert.deepEqual(opened, ["copies"]);
    assert.equal(folderStatus(view)?.textContent, folderNote);
  } finally {
    bundle.close();
  }
});

test("a failed open says so on the same line and keeps the path", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    w.mockCommands({
      getJournal: () => w.responses.getJournal,
      getJournalFolder: () => w.responses.getJournalFolder,
      openJournalFolder: () => {
        throw { kind: "retryable" };
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, w.responses.getJournalFolder.path), "path");
    const before = folderStatus(view);
    w.fireEvent.click(openButton(view));
    await until(w, () => has(view, openFailed), "failure line");
    assert.equal(folderStatus(view), before, "the same line changes text");
    assert.ok(has(view, w.responses.getJournalFolder.path));
  } finally {
    bundle.close();
  }
});

test("while the path loads or when it is missing the open button stays disabled in place", async () => {
  const bundle = await screenDom(mountSource);
  try {
    const w = bundle.open();
    let release;
    w.mockCommands({
      getJournal: () => w.responses.getJournal,
      getJournalFolder: () =>
        new Promise((resolve) => {
          release = () => resolve(w.responses.getJournalFolder);
        }),
    });
    const view = w.mountPanel();
    await until(w, () => has(view, loadingText), "loading line");
    assert.equal(openButton(view)?.disabled, true);
    assert.ok(has(view, label));
    const loadingLine = lineWith(view, loadingText);
    assert.equal(loadingLine?.tagName, "SPAN");
    assert.ok(loadingLine.className.split(" ").includes("text-caption"));
    const loadingBox = boxOf(loadingLine);
    release();
    await until(w, () => has(view, w.responses.getJournalFolder.path), "path");
    assert.equal(openButton(view)?.disabled, false);
    const pathLine = lineWith(view, w.responses.getJournalFolder.path);
    assert.equal(pathLine?.tagName, loadingLine.tagName);
    assert.ok(
      boxOf(pathLine)[2].split(" ").includes("text-caption"),
      "the row box carries the caption line height for both lines",
    );
    assert.deepEqual(
      boxOf(pathLine),
      loadingBox,
      "the path line sits in the same boxes with the same type style as the loading line",
    );
  } finally {
    bundle.close();
  }
  const other = await screenDom(mountSource);
  try {
    const w = other.open();
    w.mockCommands({
      getJournal: () => w.responses.getJournal,
      getJournalFolder: () => {
        throw { kind: "no-data" };
      },
    });
    const view = w.mountPanel();
    await until(w, () => has(view, missing), "missing line");
    assert.equal(openButton(view)?.disabled, true);
    const missingLine = lineWith(view, missing);
    assert.equal(missingLine?.tagName, "SPAN");
    assert.ok(missingLine.className.split(" ").includes("text-caption"));
  } finally {
    other.close();
  }
});
