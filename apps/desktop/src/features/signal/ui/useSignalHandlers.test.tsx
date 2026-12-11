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
  OrderRequestOutcome,
  SignalCardView,
} from "../../../shared/ipc";
import {
  err,
  ok,
  parseChartDecimal,
  parseEntityId,
  parseFreeText,
  parsePercentDisplay,
  parseTicker,
  type Result,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import type { SignalHandlers } from "./SignalActions";
import { useHandlers, type SignalActions } from "./useSignalHandlers";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
type Reply = Result<OrderRequestOutcome, IpcFailure>;

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => (parsed.kind === "ok" ? parsed.value : expect.unreachable());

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

const percent = (
  value: "55.0" | "58.5" | "62.0",
): SignalCardView["threshold"] => must(parsePercentDisplay(value));

const card: SignalCardView = {
  id: must(parseEntityId("005930")),
  name: must(parseFreeText("Samsung")),
  ticker: must(parseTicker("005930")),
  direction: "buy",
  market: "open",
  orderSwitch: "on",
  proposal: must(parseEntityId("proposal-1")),
  price: undefined,
  sizing: { kind: "pending" },
  aiProbability: percent("62.0"),
  trackedProbability: percent("58.5"),
  threshold: percent("55.0"),
  binHitRate: undefined,
  binCount: must(parseChartDecimal("0")),
  rationale: must(parseFreeText("memory")),
  counterargument: must(parseFreeText("foundry")),
  sources: [],
};

const Probe = (props: {
  readonly sources: SignalActions;
  readonly onHandlers: (handlers: SignalHandlers) => void;
}): ReactElement | null => {
  props.onHandlers(useHandlers(props.sources));
  return null;
};

const outcomeAfterRequest = async (
  onFinished: OnFinished,
  reply: Reply,
): Promise<OrderRequestOutcome | undefined> => {
  await setupHost(onFinished);
  const client = new QueryClient({
    defaultOptions: {
      queries: { retry: false, networkMode: "always" },
      mutations: { networkMode: "always" },
    },
  });
  onFinished(() => {
    client.clear();
  });
  const requestOrderApproval = vi
    .fn<SignalActions["requestOrderApproval"]>()
    .mockResolvedValue(reply);
  const sources: SignalActions = {
    signals: vi.fn<SignalActions["signals"]>(),
    requestOrderApproval,
    skipSignal: vi.fn<SignalActions["skipSignal"]>(),
    skipSignalOccurrence: vi.fn<SignalActions["skipSignalOccurrence"]>(),
  };
  const onHandlers = vi.fn<(handlers: SignalHandlers) => void>();
  act(() => {
    mountApp(
      <QueryClientProvider client={client}>
        <Probe sources={sources} onHandlers={onHandlers} />
      </QueryClientProvider>,
    );
  });
  await settle();
  const first = onHandlers.mock.lastCall?.[0] ?? expect.unreachable();
  expect(first.outcomeOf(card)).toBeUndefined();
  act(() => {
    first.onRequestApproval(card.id, card.proposal ?? expect.unreachable());
  });
  await settle();
  expect(requestOrderApproval).toHaveBeenCalledExactlyOnceWith(card.proposal);
  const latest = onHandlers.mock.lastCall?.[0] ?? expect.unreachable();
  return latest.outcomeOf(card);
};

test("an approval request that ends in a command error shows the try again outcome on the card", async ({
  onTestFinished,
}) => {
  const failure: IpcFailure = {
    kind: "command",
    error: { kind: "retryable" },
  };
  expect(await outcomeAfterRequest(onTestFinished, err(failure))).toBe("other");
});

test("an approval request that returns an outcome shows that outcome on the card", async ({
  onTestFinished,
}) => {
  expect(await outcomeAfterRequest(onTestFinished, ok("requested"))).toBe(
    "requested",
  );
});
