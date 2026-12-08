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
import {
  Card,
  EmptyState,
  Page,
  Skeleton,
  Stack,
  StatusBar,
  Text,
} from "../../../shared/ds";
import type {
  OrderHistoryRow,
  OrderHistoryView,
  OrderStatus,
  ScreenSources,
} from "../../../shared/ipc";
import {
  ok,
  parseEntityId,
  parseFreeText,
  parseMoney,
  parseQuantity,
  parseTicker,
  parseTimestamp,
  text,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import { ordersText } from "../messages";
import { useOrders, type OrdersScreenState } from "../model/orders";
import { OrdersScreen } from "./OrdersScreen";
import { OrdersStateBody } from "./OrdersViewParts";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => {
  if (parsed.kind !== "ok") return expect.unreachable();
  return parsed.value;
};

const makeRow = (
  id: "ord-1" | "ord-2" | "ord-3" | "ord-4" | "ord-5",
  status: OrderStatus,
): OrderHistoryRow => ({
  id: must(parseEntityId(id)),
  orderedAt: must(parseTimestamp("2026-11-25T09:30:00+09:00")),
  symbol: must(parseTicker("005930")),
  name: must(parseFreeText(text("nav.dashboard", "ko"))),
  side: "buy",
  quantity: must(parseQuantity("3")),
  filledQuantity: must(parseQuantity("1")),
  price: must(parseMoney("71200", "KRW")),
  filledAmount: undefined,
  status,
  progress: "unfilled",
  filledAt: undefined,
});

const sampleView = (
  refresh: OrderHistoryView["refresh"],
  rows: readonly OrderHistoryRow[],
): OrderHistoryView => ({
  recordedAt: must(parseTimestamp("2026-11-25T10:15:00+09:00")),
  refresh,
  rows,
});

const testClient = (onFinished: OnFinished): QueryClient => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, networkMode: "always" } },
  });
  onFinished(() => {
    client.clear();
  });
  return client;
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

const OrdersProbe = (props: {
  readonly load: ScreenSources["orders"];
  readonly onState: (state: OrdersScreenState) => void;
}): ReactElement => {
  const result = useOrders(props.load);
  props.onState(result.view);
  return <OrdersStateBody view={result.view} retry={result.retry} />;
};

const noop = (): void => undefined;

const body = (view: OrdersScreenState): ReactElement =>
  OrdersStateBody({ view, retry: noop });

test("OrdersScreen uses scroll layout and covers loading, empty, and error states", () => {
  const load = (): ReturnType<ScreenSources["orders"]> =>
    Promise.resolve(ok(sampleView("complete", [])));
  expect(OrdersScreen({ load, onBack: noop })).toMatchObject({
    type: Page,
    props: {
      title: ordersText("title", "ko"),
      actions: { label: ordersText("backToHome", "ko"), onPress: noop },
    },
  });
  expect(body({ status: "loading" })).toMatchObject({
    type: Card,
    props: {
      title: ordersText("loadingTitle", "ko"),
      children: { type: Skeleton },
    },
  });
  expect(body({ status: "empty" })).toMatchObject({
    type: EmptyState,
    props: {
      title: ordersText("emptyTitle", "ko"),
      children: ordersText("emptyBody", "ko"),
    },
  });
  expect(
    body({
      status: "error",
      failure: { kind: "command", error: { kind: "retryable" } },
    }),
  ).toMatchObject({
    type: EmptyState,
    props: {
      title: ordersText("errorTitle", "ko"),
      children: ordersText("errorBody", "ko"),
      action: { label: ordersText("retry", "ko"), onPress: noop },
    },
  });
});

test("OrdersStateBody omits ghost stack when complete and keeps warning on empty partial failure", () => {
  const notice = {
    type: Text,
    props: { children: ordersText("readOnlyNotice", "ko") },
  };
  const complete = sampleView("complete", [makeRow("ord-1", "pending")]);
  expect(body({ status: "ready", data: complete })).toMatchObject({
    type: Stack,
    props: { children: [expect.anything(), [], expect.anything(), notice] },
  });
  const partial = sampleView("partial-failure", []);
  expect(body({ status: "ready", data: partial })).toMatchObject({
    type: Stack,
    props: {
      children: [
        expect.anything(),
        {
          type: StatusBar,
          props: {
            tone: "warning",
            children: ordersText("partialRefreshNotice", "ko"),
          },
        },
        { type: EmptyState, props: { title: ordersText("emptyTitle", "ko") } },
        notice,
      ],
    },
  });
});

test("OrdersScreen mounts into DOM with empty partial-failure ready and all badge variants", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const seen = vi.fn<(state: OrdersScreenState) => void>();
  const emptyPartial = sampleView("partial-failure", []);
  const rows = [
    makeRow("ord-1", "pending"),
    makeRow("ord-2", "partial-filled"),
    makeRow("ord-3", "canceled"),
    makeRow("ord-4", "replaced"),
    makeRow("ord-5", "rejected"),
  ];
  const loadEmpty = vi
    .fn<ScreenSources["orders"]>()
    .mockResolvedValueOnce(ok(emptyPartial));
  const loadFull = vi
    .fn<ScreenSources["orders"]>()
    .mockResolvedValueOnce(ok(sampleView("partial-failure", rows)));
  act(() => {
    mountApp(
      <Stack gap="space-2">
        <QueryClientProvider client={testClient(onTestFinished)}>
          <OrdersProbe load={loadEmpty} onState={seen} />
        </QueryClientProvider>
        <QueryClientProvider client={testClient(onTestFinished)}>
          <OrdersScreen load={loadFull} onBack={noop} />
        </QueryClientProvider>
      </Stack>,
    );
  });
  await act(async () => {
    expect(await vi.advanceTimersByTimeAsync(0)).toBeDefined();
  });
  expect(seen.mock.lastCall?.[0]).toStrictEqual({
    status: "ready",
    data: emptyPartial,
  });
  expect(loadFull).toHaveBeenCalledTimes(1);
});
