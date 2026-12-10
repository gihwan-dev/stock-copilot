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
  IpcFailure,
  LiveTelemetryView,
  PortfolioView,
} from "../../../shared/ipc";
import { err, screenKeys, type Result } from "../../../shared/lib";
import { mountApp, pacedRefetchMs } from "../../../shared/platform";
import { useLiveTelemetry, type LiveTelemetryLoad } from "./telemetry";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Reply = Result<PortfolioView, IpcFailure>;

const failed: Reply = err({ kind: "timeout" });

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
  readonly load: LiveTelemetryLoad;
  readonly onRetry: (retry: () => void) => void;
}): ReactElement | null => {
  props.onRetry(useLiveTelemetry(props.load).refreshNow);
  return null;
};

const paceNow = (client: QueryClient): ReturnType<typeof pacedRefetchMs> => {
  const query = client
    .getQueryCache()
    .find<Reply>({ queryKey: screenKeys.portfolio });
  return query === undefined
    ? expect.unreachable()
    : pacedRefetchMs(query, 2000);
};

test("useLiveTelemetry refresh now forgets the backoff of the screens it refreshes so they restart from the base interval", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onTestFinished(() => {
    client.clear();
  });
  const telemetryFailed: Result<LiveTelemetryView, IpcFailure> = err({
    kind: "timeout",
  });
  const load = vi.fn<LiveTelemetryLoad>().mockResolvedValue(telemetryFailed);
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
      expect(client.setQueryData(screenKeys.portfolio, failed)).toStrictEqual(
        failed,
      );
    });
    return paceNow(client);
  });
  expect(seeded).toStrictEqual([2000, 4000, 8000]);
  const retry = onRetry.mock.lastCall?.[0] ?? expect.unreachable();
  act(() => {
    retry();
  });
  await settle();
  expect(load).toHaveBeenCalledTimes(2);
  expect(paceNow(client)).toBe(2000);
});
