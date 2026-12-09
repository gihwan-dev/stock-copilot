import {
  defaultScheduler,
  environmentManager,
  focusManager,
  notifyManager,
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { act, type ReactElement } from "react";
import { expect, test, vi } from "vitest";
import { builtinEnvironments } from "vitest/runtime";
import { Text } from "../../../shared/ds";
import type {
  LiveTelemetryView,
  ScreenSources,
  WeeklyReviewView,
} from "../../../shared/ipc";
import {
  err,
  ok,
  parseFreeText,
  parseTimestamp,
  queryKeys,
  text,
  type FreeText,
  type UiText,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import { weeklyReviewText } from "../messages";
import {
  useWeeklyReview,
  type WeeklyReviewRefetchPhase,
} from "../model/weekly-review";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;

const mustFree = (raw: UiText | "other-briefing" | "005930"): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

const setupHost = async (onFinished: OnFinished): Promise<void> => {
  const sandbox = {};
  const env = await builtinEnvironments.jsdom.setup(sandbox, {
    jsdom: {
      html: '<!doctype html><html><body><div id="root"></div></body></html>',
    },
  });
  expect.assert(
    "document" in sandbox &&
      "Node" in sandbox &&
      "Element" in sandbox &&
      "HTMLElement" in sandbox &&
      "SVGElement" in sandbox,
  );
  const wasServer = environmentManager.isServer();
  environmentManager.setIsServer(() => false);
  focusManager.setFocused(true);
  notifyManager.setScheduler((cb) => {
    cb();
  });
  const timers = vi
    .stubGlobal("window", sandbox)
    .stubGlobal("document", sandbox.document)
    .stubGlobal("Node", sandbox.Node)
    .stubGlobal("Element", sandbox.Element)
    .stubGlobal("HTMLElement", sandbox.HTMLElement)
    .stubGlobal("SVGElement", sandbox.SVGElement)
    .stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
    .useFakeTimers();
  onFinished(() => env.teardown(sandbox));
  onFinished(() => {
    notifyManager.setScheduler(defaultScheduler);
    focusManager.setFocused(undefined);
    environmentManager.setIsServer(() => wasServer);
    expect(timers.useRealTimers()).toBeDefined();
  });
};

const telemetryView = (
  tasks: LiveTelemetryView["activeTasks"],
): LiveTelemetryView => {
  const now = parseTimestamp("2026-12-09T09:00:00+09:00");
  if (now.kind === "err") return expect.unreachable();
  return {
    serverNow: now.value,
    marketLink: "polling",
    krMarket: "open",
    usMarket: "closed",
    activeTasks: tasks,
    channels: [],
  };
};

const PhaseProbe = (props: {
  readonly load: ScreenSources["weeklyReview"];
  readonly onPhase: (phase: WeeklyReviewRefetchPhase) => void;
}): ReactElement => {
  const review = useWeeklyReview(props.load);
  props.onPhase(review.phase);
  return <Text>{text("app.homeTitle", "ko")}</Text>;
};

const setTelemetry = (
  client: QueryClient,
  tasks: LiveTelemetryView["activeTasks"],
): void => {
  act(() => {
    expect(
      client.setQueryData(queryKeys.liveTelemetry, ok(telemetryView(tasks))),
    ).toBeDefined();
  });
};

test("useWeeklyReview turns fetching on only while weekly-review job is active in telemetry and stays idle for estimates or no-data", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onTestFinished(() => {
    client.clear();
  });
  const weeklyDetail = mustFree(weeklyReviewText("weeklyReview.title", "ko"));
  const otherDetail = mustFree("other-briefing");
  const estimateDetail = mustFree("005930");
  const emptyView: WeeklyReviewView = { status: "empty" };
  const load = vi
    .fn<ScreenSources["weeklyReview"]>()
    .mockResolvedValueOnce(ok(emptyView))
    .mockResolvedValueOnce(
      err({ kind: "command", error: { kind: "no-data" } }),
    );
  const onPhase = vi.fn<(phase: WeeklyReviewRefetchPhase) => void>();
  act(() => {
    mountApp(
      <QueryClientProvider client={client}>
        <PhaseProbe load={load} onPhase={onPhase} />
      </QueryClientProvider>,
    );
  });
  await act(async () => {
    expect(await vi.advanceTimersByTimeAsync(0)).toBeDefined();
  });
  expect(onPhase.mock.lastCall?.[0]).toBe("idle");

  setTelemetry(client, [
    { kind: "estimate", detail: estimateDetail },
    { kind: "briefing", detail: otherDetail },
  ]);
  expect(onPhase.mock.lastCall?.[0]).toBe("idle");

  setTelemetry(client, [{ kind: "briefing", detail: weeklyDetail }]);
  expect(onPhase.mock.lastCall?.[0]).toBe("fetching");

  setTelemetry(client, []);
  expect(onPhase.mock.lastCall?.[0]).toBe("idle");

  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.weeklyReview });
    expect(await vi.advanceTimersByTimeAsync(0)).toBeDefined();
  });
  expect(onPhase.mock.lastCall?.[0]).toBe("idle");
});
