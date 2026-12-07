import assert from "node:assert/strict";
import { join } from "node:path";
import test from "node:test";
import { launchBrowser } from "../../../harness/screen-audit/run.mjs";
import { build } from "vite";
import { desktopRoot } from "./paths.mjs";

const entry = join(desktopRoot, "chat-composer-steady-fixture.tsx");
const fixture = `
import React from "react";
import { createRoot } from "react-dom/client";
import { QueryClientProvider } from "@tanstack/react-query";
import { createAppQueryClient } from "./src/app/query";
import { ChatPanel } from "./src/features/chat";
import { mockCommands } from "./src/shared/ipc/testing/mockBindings";
import "./src/shared/ds/theme.css";
let finish;
mockCommands({
  getChatHistory: () => ({session_id:"main-chat", entries:[], active_turn:null}),
  sendChatMessage: ({request}) => new Promise(resolve => {
    finish = () => resolve({...request,status:"Cancelled",mode:"FreshAnalysis",
      actual_model:null,first_token_latency_ms:null,resets_at_unix_seconds:null,failure_reason:null});
  }),
  cancelChatTurn: ({request}) => {
    finish();
    return {turn_id:request.turn_id,outcome:"Signaled"};
  }
});
createRoot(document.querySelector("main")).render(
  <QueryClientProvider client={createAppQueryClient()}>
    <ChatPanel>{({messages,composer}) => <>
      <section style={{flex:"1",overflow:"auto"}}>{messages}</section>
      <footer>{composer}</footer>
    </>}</ChatPanel>
  </QueryClientProvider>
);`;

const bundleFixture = async () => {
  const bundle = await build({
    root: desktopRoot,
    logLevel: "silent",
    plugins: [
      {
        name: "chat-composer-steady-fixture",
        resolveId: (id) => (id === entry ? entry : undefined),
        load: (id) => (id === entry ? fixture : undefined),
      },
    ],
    define: { "process.env.NODE_ENV": '"production"' },
    build: {
      write: false,
      lib: { entry, name: "ChatComposerSteadyFixture", formats: ["iife"] },
    },
  });
  return [bundle].flat()[0].output;
};

const geometry = (page) =>
  page.evaluate(() => {
    const footer = globalThis.document.querySelector("main > footer");
    const box = (node) => {
      const rect = node.getBoundingClientRect();
      return [rect.x, rect.y, rect.width, rect.height].map((value) =>
        Math.round(value),
      );
    };
    return {
      footer: box(footer),
      input: box(footer.querySelector("textarea")),
      hint: box(footer.querySelector("p")),
      actions: [...footer.querySelectorAll("button")].map((button) => ({
        name: button.textContent,
        box: box(button),
      })),
    };
  });

test("the composer keeps its height, hint and action slot while a reply is sent and stopped", async () => {
  const output = await bundleFixture();
  const browser = await launchBrowser();
  try {
    for (const width of [240, 320, 640]) {
      const page = await browser.newPage({ viewport: { width, height: 600 } });
      await page.route("http://chat.test/", (route) =>
        route.fulfill({
          contentType: "text/html",
          body: '<main style="height:100vh;display:flex;flex-direction:column"></main>',
        }),
      );
      await page.goto("http://chat.test/");
      await page.addStyleTag({
        content: output.find((item) => item.fileName.endsWith(".css")).source,
      });
      await page.addScriptTag({
        content: output.find((item) => item.type === "chunk").code,
      });
      const input = page.getByRole("textbox");
      await input.fill("질문");
      const ready = await geometry(page);
      assert.deepEqual(
        ready.actions.map((action) => action.name),
        ["보내기"],
        `${width}`,
      );
      await input.press("Enter");
      const stop = page.getByRole("button", { name: "멈추기" });
      await stop.waitFor();
      const sending = await geometry(page);
      assert.deepEqual(
        sending.actions.map((action) => action.name),
        ["멈추기"],
        `${width}`,
      );
      assert.deepEqual(sending.footer, ready.footer, `${width} footer`);
      assert.deepEqual(sending.input, ready.input, `${width} input`);
      assert.deepEqual(sending.hint, ready.hint, `${width} hint`);
      assert.deepEqual(
        sending.actions[0].box,
        ready.actions[0].box,
        `${width} action`,
      );
      await stop.click();
      await stop.waitFor({ state: "detached" });
      await input.fill("질문");
      assert.deepEqual(await geometry(page), ready, `${width} after stop`);
      await page.close();
    }
  } finally {
    await browser.close();
  }
});
