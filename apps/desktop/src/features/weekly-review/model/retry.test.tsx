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
  ScreenSources,
  WeeklyReviewView,
} from "../../../shared/ipc";
import { err, screenKeys, type Result } from "../../../shared/lib";
import { mountApp, pacedRefetchMs } from "../../../shared/platform";
import { useWeeklyReview } from "./weekly-review";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Reply = Result<WeeklyReviewView, IpcFailure>;

const failed: Reply = err({ kind: "timeout" });
const broken: Reply = err({ kind: "command", error: { kind: "bug" } });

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
  readonly load: ScreenSources["weeklyReview"];
  readonly onRetry: (retry: () => void) => void;
}): ReactElement | null => {
  props.onRetry(useWeeklyReview(props.load).retry);
  return null;
};

const paceNow = (client: QueryClient): ReturnType<typeof pacedRefetchMs> => {
  const query = client
    .getQueryCache()
    .find<Reply>({ queryKey: screenKeys.weeklyReview });
  return query === undefined
    ? expect.unreachable()
    : pacedRefetchMs(query, 2000);
};

test("useWeeklyReview retry forgets the backoff of its query so the next failure waits only the base interval", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onTestFinished(() => {
    client.clear();
  });
  const load = vi
    .fn<ScreenSources["weeklyReview"]>()
    .mockResolvedValueOnce(broken)
    .mockResolvedValue(failed);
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
        client.setQueryData(screenKeys.weeklyReview, failed),
      ).toStrictEqual(failed);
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
