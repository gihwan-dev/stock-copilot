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
  PortfolioView,
  ScreenSources,
} from "../../../shared/ipc";
import { err, screenKeys, type Result } from "../../../shared/lib";
import { mountApp, pacedRefetchMs } from "../../../shared/platform";
import { usePortfolio } from "./portfolio";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Reply = Result<PortfolioView, IpcFailure>;
type Stops = Result<HoldingStopsView, IpcFailure>;

const failed: Reply = err({ kind: "timeout" });
const stopsFailed: Stops = err({ kind: "timeout" });

const setupHost = async (onFinished: OnFinished): Promise<void> => {
  const sandbox = {};
  const env = await builtinEnvironments.jsdom.setup(sandbox, {
    jsdom: {
      html: '<!doctype html><html><body><div id="root"></div></body></html>',
    },
  });
  expect.assert("document" in sandbox && "Node" in sandbox);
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

const settle = async (): Promise<void> => {
  await act(async () => {
    expect(await vi.advanceTimersByTimeAsync(0)).toBeDefined();
  });
};

const Probe = (props: {
  readonly load: ScreenSources["portfolio"];
  readonly onRetry: (retry: () => void) => void;
}): ReactElement | null => {
  props.onRetry(usePortfolio(props.load, "enabled").retry);
  return null;
};

const paceNow = (client: QueryClient): ReturnType<typeof pacedRefetchMs> => {
  const query = client
    .getQueryCache()
    .find<Stops>({ queryKey: screenKeys.holdingStops });
  return query === undefined
    ? expect.unreachable()
    : pacedRefetchMs(query, 15_000);
};

test("usePortfolio retry forgets the backoff of the holding stop query under its keys so it restarts from the base interval", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onTestFinished(() => {
    client.clear();
  });
  const load = vi.fn<ScreenSources["portfolio"]>().mockResolvedValue(failed);
  const onRetry = vi.fn<(retry: () => void) => void>();
  act(() => {
    mountApp(
      <QueryClientProvider client={client}>
        <Probe load={load} onRetry={onRetry} />
      </QueryClientProvider>,
    );
  });
  await settle();
  const seeded = Array.from({ length: 3 }, () => {
    act(() => {
      expect(
        client.setQueryData(screenKeys.holdingStops, stopsFailed),
      ).toStrictEqual(stopsFailed);
    });
    return paceNow(client);
  });
  expect(seeded).toStrictEqual([15_000, 30_000, 60_000]);
  const retry = onRetry.mock.lastCall?.[0] ?? expect.unreachable();
  act(() => {
    retry();
  });
  await settle();
  expect(load).toHaveBeenCalledTimes(2);
  expect(paceNow(client)).toBe(15_000);
});
