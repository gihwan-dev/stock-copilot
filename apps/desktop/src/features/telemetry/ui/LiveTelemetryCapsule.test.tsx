import {
  defaultScheduler,
  environmentManager,
  focusManager,
  notifyManager,
  QueryClient,
  QueryClientProvider,
  useQuery,
} from "@tanstack/react-query";
import { act, type ReactElement } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import { Page, Text } from "../../../shared/ds";
import type {
  LiveTelemetryView,
  MarketLinkState,
  TelemetryChannel,
  TelemetryTask,
} from "../../../shared/ipc";
import {
  ok,
  parseFreeText,
  parseTimestamp,
  queryKeys,
  referenceTimestampScope,
  text,
  type FreeText,
  type Timestamp,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import { telemetryText, type TelemetryMessageKey } from "../messages";
import type { LiveTelemetryLoad } from "../model/telemetry";
import {
  useLiveTelemetryHeaderOverlay,
  type LiveTelemetryHeaderOverlay,
} from "./LiveTelemetryCapsule";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
const ReferenceTimestamp = referenceTimestampScope.Provider;
const noop = (): void => undefined;
const neverResolves = (): Promise<"ready"> => new Promise<never>(noop);
const flush = (): Promise<void> =>
  act(async () => {
    expect(await vi.advanceTimersByTimeAsync(0)).toBeDefined();
  });
const must = <T,>(
  p: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => (p.kind === "ok" ? p.value : expect.unreachable());
const todayAt = must(parseTimestamp("2026-12-09T09:10:00+09:00"));
const yesterdayAt = must(parseTimestamp("2026-12-08T15:30:00+09:00"));
const channelDefs: readonly (readonly [
  TelemetryChannel["id"],
  TelemetryChannel["transport"],
  Timestamp | undefined,
])[] = [
  ["toss-quote", "socket", todayAt],
  ["account-sync", "polling", yesterdayAt],
  ["exchange-rate", "scheduled", todayAt],
  ["disclosures-news", "scheduled", yesterdayAt],
  ["fundamentals-macro", "scheduled", undefined],
  ["ai-jobs", "on-demand", undefined],
];
const sampleView = (
  marketLink: MarketLinkState,
  activeTasks: readonly TelemetryTask[] = [],
): LiveTelemetryView => ({
  serverNow: must(parseTimestamp("2026-12-09T09:15:00+09:00")),
  marketLink,
  krMarket: marketLink === "market-closed" ? "closed" : "open",
  usMarket: "closed",
  lastCheckedAt: todayAt,
  activeTasks,
  channels: channelDefs.map(([id, transport, at]) => ({
    id,
    transport,
    health: id === "toss-quote" ? "live" : "idle",
    ...(at === undefined ? {} : { lastReceivedAt: at }),
  })),
});
const readyReply = (): Promise<"ready"> => Promise.resolve("ready");
const Harness = (props: {
  readonly load: LiveTelemetryLoad;
  readonly onOpenStatus: () => void;
  readonly onOverlay: (overlay: LiveTelemetryHeaderOverlay) => void;
  readonly screenLoad?: (() => Promise<"ready">) | undefined;
}): ReactElement => {
  expect(
    useQuery({
      queryKey: queryKeys.portfolio,
      queryFn: props.screenLoad ?? readyReply,
      enabled: props.screenLoad !== undefined,
    }),
  ).toBeDefined();
  const t = useLiveTelemetryHeaderOverlay(props.onOpenStatus, props.load);
  props.onOverlay(t.headerOverlay);
  return (
    <ReferenceTimestamp value={t.serverNow}>
      <Page title={text("app.homeTitle", "ko")} headerOverlay={t.headerOverlay}>
        <Text>{text("app.readySummary", "ko")}</Text>
        {t.headerOverlay.visibility === "open" ? t.headerOverlay.content : []}
      </Page>
    </ReferenceTimestamp>
  );
};
const setupDom = async (
  onFinished: OnFinished,
): Promise<(fragment: FreeText) => void> => {
  const box = {};
  const env = await builtinEnvironments.jsdom.setup(box, {
    jsdom: {
      html: '<!doctype html><html><body><div id="root"></div></body></html>',
    },
  });
  expect.assert(
    "document" in box &&
      "Node" in box &&
      "Element" in box &&
      "HTMLElement" in box &&
      "SVGElement" in box,
  );
  const wasServer = environmentManager.isServer();
  environmentManager.setIsServer(() => false);
  focusManager.setFocused(true);
  notifyManager.setScheduler((cb) => {
    cb();
  });
  const timers = vi
    .stubGlobal("window", box)
    .stubGlobal("document", box.document)
    .stubGlobal("Node", box.Node)
    .stubGlobal("Element", box.Element)
    .stubGlobal("HTMLElement", box.HTMLElement)
    .stubGlobal("SVGElement", box.SVGElement)
    .stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
    .useFakeTimers();
  onFinished(() => {
    notifyManager.setScheduler(defaultScheduler);
    focusManager.setFocused(undefined);
    environmentManager.setIsServer(() => wasServer);
    expect(timers.useRealTimers()).toBeDefined();
    return env.teardown(box);
  });
  return (fragment): void => {
    expect(box.document).toHaveProperty(
      "body.innerHTML",
      expect.stringContaining(fragment),
    );
  };
};
type MountResult = {
  readonly has: (fragment: FreeText) => void;
  readonly overlay: () => LiveTelemetryHeaderOverlay;
};
const mountHarness = async (
  onFinished: OnFinished,
  load: LiveTelemetryLoad,
  options?: {
    readonly onOpenStatus?: () => void;
    readonly screenLoad?: () => Promise<"ready">;
  },
): Promise<MountResult> => {
  const has = await setupDom(onFinished);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onFinished(() => {
    client.clear();
  });
  const seen = vi.fn<(overlay: LiveTelemetryHeaderOverlay) => void>();
  act(() => {
    mountApp(
      <QueryClientProvider client={client}>
        <Harness
          load={load}
          onOpenStatus={options?.onOpenStatus ?? noop}
          onOverlay={seen}
          screenLoad={options?.screenLoad}
        />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    has,
    overlay: () => seen.mock.lastCall?.[0] ?? expect.unreachable(),
  };
};
const keyText = (key: TelemetryMessageKey): FreeText =>
  must(parseFreeText(telemetryText(key, "ko")));
test.for<
  readonly [MarketLinkState, TelemetryMessageKey, "idle" | "task" | "fetching"]
>([
  ["stream-connected", "link.stream-connected", "idle"],
  ["polling", "link.polling", "idle"],
  ["market-closed", "link.market-closed", "idle"],
  ["disconnected", "link.disconnected", "idle"],
  ["stream-connected", "task.research", "task"],
  ["stream-connected", "fetching.generic", "fetching"],
])(
  "renders capsule trigger label for %s (%s)",
  async ([link, key, mode], ctx) => {
    const tasks: readonly TelemetryTask[] =
      mode === "task"
        ? [{ kind: "research", detail: must(parseFreeText("candidates")) }]
        : [];
    const { has } = await mountHarness(
      ctx.onTestFinished,
      () => Promise.resolve(ok(sampleView(link, tasks))),
      mode === "fetching" ? { screenLoad: neverResolves } : undefined,
    );
    has(keyText(key));
  },
);
test("popover lists 6 channels, refreshes queries, and navigates to status", async ({
  onTestFinished,
}) => {
  const onOpenStatus = vi.fn<() => void>();
  const loadTelemetry = vi
    .fn<LiveTelemetryLoad>()
    .mockResolvedValue(ok(sampleView("stream-connected")));
  const loadPortfolio = vi
    .fn<() => Promise<"ready">>()
    .mockResolvedValue("ready");
  const { has, overlay } = await mountHarness(onTestFinished, loadTelemetry, {
    onOpenStatus,
    screenLoad: loadPortfolio,
  });
  act(() => {
    overlay().onChange("open");
  });
  await flush();
  channelDefs.forEach(([id]) => {
    has(keyText(`channel.${id}`));
  });
  has(keyText("activeTasksEmpty"));
  has(must(parseFreeText(`${text("time.today", "ko")} 09:10`)));
  has(must(parseFreeText(`${text("time.yesterday", "ko")} 15:30`)));
  act(() => {
    overlay().content.props.onRefresh();
  });
  await flush();
  expect(loadPortfolio).toHaveBeenCalledTimes(2);
  expect(loadTelemetry).toHaveBeenCalledTimes(2);
  act(() => {
    overlay().content.props.onOpenStatus();
  });
  expect(onOpenStatus).toHaveBeenCalledTimes(1);
  expect(overlay().visibility).toBe("closed");
});
