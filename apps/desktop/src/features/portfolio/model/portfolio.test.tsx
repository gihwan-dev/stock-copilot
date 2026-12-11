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
import type {
  HoldingStopsView,
  IpcFailure,
  ScreenSources,
} from "../../../shared/ipc";
import {
  err,
  ok,
  parseEntityId,
  parseMoney,
  parsePercentDisplay,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import { useHoldingStops, type HoldingStopsState } from "./portfolio";

type Step =
  "settle" | "before-retry" | "retry-tick" | "interval" | "before-cap" | "idle";
type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;

const stepMs = (step: Step): 0 | 14_999 | 1 | 15_000 | 59_999 | 60_000 => {
  switch (step) {
    case "settle":
      return 0;
    case "before-retry":
      return 14_999;
    case "retry-tick":
      return 1;
    case "interval":
      return 15_000;
    case "before-cap":
      return 59_999;
    case "idle":
      return 60_000;
  }
};

const readyView = (): HoldingStopsView | undefined => {
  const first = parseEntityId("005930");
  const second = parseEntityId("000660");
  const line = parseMoney("64000", "KRW");
  const gapRate = parsePercentDisplay("10.36");
  if (first.kind !== "ok" || second.kind !== "ok") return undefined;
  if (line.kind !== "ok" || gapRate.kind !== "ok") return undefined;
  const stop = {
    line: line.value,
    gapRate: gapRate.value,
    standing: "holding" as const,
  };
  return {
    rows: [
      {
        id: first.value,
        reading: { kind: "ready", stop, storedAt: undefined },
      },
      { id: second.value, reading: { kind: "no-entry" } },
    ],
  };
};

const Probe = (props: {
  readonly load: ScreenSources["holdingStops"];
  readonly onState: (state: HoldingStopsState) => void;
}): ReactElement | null => {
  props.onState(useHoldingStops(props.load));
  return null;
};

const setupHost = async (onFinished: OnFinished): Promise<void> => {
  const sandbox = {};
  const environment = await builtinEnvironments.jsdom.setup(sandbox, {
    jsdom: {
      html: '<!doctype html><html><body><div id="root"></div></body></html>',
    },
  });
  expect.assert("document" in sandbox);
  expect.assert("Node" in sandbox);
  const wasServer = environmentManager.isServer();
  environmentManager.setIsServer(() => false);
  focusManager.setFocused(true);
  notifyManager.setScheduler((callback) => {
    callback();
  });
  const timers = vi
    .stubGlobal("window", sandbox)
    .stubGlobal("document", sandbox.document)
    .stubGlobal("Node", sandbox.Node)
    .stubGlobal("IS_REACT_ACT_ENVIRONMENT", true)
    .useFakeTimers();
  onFinished(() => environment.teardown(sandbox));
  onFinished(() => {
    notifyManager.setScheduler(defaultScheduler);
    focusManager.setFocused(undefined);
    environmentManager.setIsServer(() => wasServer);
    const restored = timers.useRealTimers();
    expect(restored).toBeDefined();
  });
};

const advance = async (step: Step): Promise<void> => {
  await act(async () => {
    const moved = await vi.advanceTimersByTimeAsync(stepMs(step));
    expect(moved).toBeDefined();
  });
};

const mountStops = async (
  load: ScreenSources["holdingStops"],
  onState: (state: HoldingStopsState) => void,
  onFinished: OnFinished,
): Promise<void> => {
  await setupHost(onFinished);
  const client = new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        refetchOnWindowFocus: false,
        networkMode: "always",
      },
    },
  });
  onFinished(() => {
    client.clear();
  });
  act(() => {
    mountApp(
      <QueryClientProvider client={client}>
        <Probe load={load} onState={onState} />
      </QueryClientProvider>,
    );
  });
  await advance("settle");
};

const pollingViews = ():
  | { readonly partial: HoldingStopsView; readonly settled: HoldingStopsView }
  | undefined => {
  const base = readyView();
  const delayed = parseEntityId("035420");
  const unlisted = parseEntityId("ANT");
  if (base === undefined || delayed.kind !== "ok" || unlisted.kind !== "ok")
    return undefined;
  const settled: HoldingStopsView = {
    rows: [
      ...base.rows,
      { id: unlisted.value, reading: { kind: "unavailable" } },
    ],
  };
  return {
    settled,
    partial: {
      rows: [
        ...settled.rows,
        { id: delayed.value, reading: { kind: "delayed" } },
      ],
    },
  };
};

test("useHoldingStops retries after 15 seconds, keeps doubling the wait while failures and delayed rows continue, and stops once settled even with uncomputable rows", async ({
  onTestFinished,
}) => {
  const views = pollingViews();
  expect(views).toBeDefined();
  if (views === undefined) return;
  const timeout: IpcFailure = { kind: "timeout" };
  const retryable: IpcFailure = {
    kind: "command",
    error: { kind: "retryable" },
  };
  const load = vi
    .fn<ScreenSources["holdingStops"]>()
    .mockResolvedValueOnce(err(timeout))
    .mockResolvedValueOnce(err(retryable))
    .mockResolvedValueOnce(ok(views.partial))
    .mockResolvedValueOnce(ok(views.settled));
  const seen = vi.fn<(state: HoldingStopsState) => void>();
  await mountStops(load, seen, onTestFinished);
  expect(load).toHaveBeenCalledTimes(1);
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "error",
    failure: timeout,
  });

  await advance("before-retry");
  expect(load).toHaveBeenCalledTimes(1);

  await advance("retry-tick");
  expect(load).toHaveBeenCalledTimes(2);
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "error",
    failure: retryable,
  });

  await advance("interval");
  expect(load).toHaveBeenCalledTimes(2);

  await advance("interval");
  expect(load).toHaveBeenCalledTimes(3);
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "ready",
    data: views.partial,
  });

  await advance("before-cap");
  expect(load).toHaveBeenCalledTimes(3);

  await advance("retry-tick");
  expect(load).toHaveBeenCalledTimes(4);
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "ready",
    data: views.settled,
  });

  await advance("idle");
  expect(load).toHaveBeenCalledTimes(4);
});

test("useHoldingStops stops polling immediately when an empty holding list is returned", async ({
  onTestFinished,
}) => {
  const load = vi
    .fn<ScreenSources["holdingStops"]>()
    .mockResolvedValue(ok({ rows: [] }));
  const seen = vi.fn<(state: HoldingStopsState) => void>();
  await mountStops(load, seen, onTestFinished);
  expect(load).toHaveBeenCalledTimes(1);
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "ready",
    data: { rows: [] },
  });
  await advance("idle");
  expect(load).toHaveBeenCalledTimes(1);
});
