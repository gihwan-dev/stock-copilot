import assert from "node:assert/strict";
import { test } from "node:test";
import { join } from "node:path";
import { desktopRoot } from "./paths.mjs";
import { screenDom } from "./screen-dom.mjs";

test("the candidate card says which market was left out when its stock warnings could not be read", async () => {
  const research = join(
    desktopRoot,
    "src/features/research/ui/DashboardResearch.tsx",
  );
  const bundle = await screenDom(`
    import {createElement as h} from "react";
    import {render,cleanup} from "@testing-library/react";
    import {QueryClientProvider} from "@tanstack/react-query";
    import {createAppQueryClient} from QUERY_ENTRY;
    import {mockCommands} from MOCK_IPC_ENTRY;
    import {useDashboardResearch} from ${JSON.stringify(research)};
    window.cleanup = cleanup;
    window.show = (candidates) => {
      const plain = {status:"empty",asOf:null,entries:[],sources:[]};
      mockCommands({getDashboardResearch:()=>({holdings:plain,candidates,economy:plain})});
      const Report = () => useDashboardResearch(()=>{})("candidates").content;
      return render(h(QueryClientProvider,{client:createAppQueryClient()},h(Report)));
    };
  `);
  const us = "종목 경고를 확인하지 못해 미국 후보를 이번에 뺐어요.";
  const kr = "종목 경고를 확인하지 못해 국내 후보를 이번에 뺐어요.";
  try {
    const w = bundle.open();
    const empty = { status: "empty", asOf: null, entries: [], sources: [] };
    const one = w.show({ ...empty, notices: ["usWarningsUnread"] });
    assert.ok(await one.findByText(us, { exact: true }));
    assert.ok(one.getByText("아직 조사 결과가 없어요.", { exact: true }));
    assert.equal(one.queryByText(kr, { exact: true }), null);
    w.cleanup();

    const both = w.show({
      ...empty,
      notices: ["krWarningsUnread", "usWarningsUnread"],
    });
    assert.ok(await both.findByText(kr, { exact: true }));
    assert.ok(both.getByText(us, { exact: true }));
    w.cleanup();

    const ready = w.show({
      status: "ready",
      asOf: null,
      entries: [{ symbol: null, body: "수주가 늘었습니다 [1]." }],
      sources: [{ title: "공개 자료", url: null, observedAt: null }],
      notices: ["usWarningsUnread"],
    });
    assert.ok(await ready.findByText(us, { exact: true }));
    w.cleanup();

    const old = w.show(empty);
    assert.ok(
      await old.findByText("아직 조사 결과가 없어요.", { exact: true }),
    );
    assert.equal(old.queryByText(us, { exact: true }), null);
    assert.equal(old.queryByText(kr, { exact: true }), null);
  } finally {
    bundle.close();
  }
});
