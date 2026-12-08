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
  Badge,
  Card,
  EmptyState,
  Page,
  Skeleton,
  Stack,
  StatusBar,
  Table,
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
  type UiText,
} from "../../../shared/lib";
import { mountApp } from "../../../shared/platform";
import { ordersText, type OrdersMessageKey } from "../messages";
import { useOrders, type OrdersScreenState } from "../model/orders";
import { OrdersScreen } from "./OrdersScreen";
import { OrdersStateBody } from "./OrdersViewParts";

type OnFinished = (cleanup: () => PromiseLike<void> | void) => void;
const noop = (): void => undefined;
const t = (key: OrdersMessageKey): UiText => ordersText(key, "ko");
const body = (view: OrdersScreenState): ReactElement =>
  OrdersStateBody({ view, retry: noop });
const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => (parsed.kind === "ok" ? parsed.value : expect.unreachable());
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
const badgeExpectations = [
  ["0", "primary", "statusPending"],
  ["1", "primary", "statusPartialFilled"],
  ["2", "neutral", "statusCanceled"],
  ["3", "neutral", "statusReplaced"],
  ["4", "alert", "statusRejected"],
] as const;
const warn = t("partialRefreshNotice");
const assertFullPartial = (data: OrderHistoryView): void => {
  const tree = body({ status: "ready", data });
  const r = tree.props;
  expect(tree.type).toBe(Stack);
  expect(r).toHaveProperty("children.1.type", StatusBar);
  expect(r).toHaveProperty("children.1.props.tone", "warning");
  expect(r).toHaveProperty("children.1.props.children", warn);
  expect(r).not.toHaveProperty("children.1.props.action");
  expect(r).toHaveProperty("children.2.type", Table.Root);
  expect(r).toHaveProperty("children.2.props.caption", t("tableCaption"));
  badgeExpectations.forEach(([idx, tone, key]) => {
    const p = `children.2.props.children.1.props.children.${idx}.props.children.7.props.children`;
    expect(r).toHaveProperty(`${p}.type`, Badge);
    expect(r).toHaveProperty(`${p}.props.tone`, tone);
    expect(r).toHaveProperty(`${p}.props.children`, t(key));
  });
  expect(r).toHaveProperty("children.3.type", Text);
  expect(r).toHaveProperty("children.3.props.children", t("readOnlyNotice"));
};

test("OrdersScreen uses scroll layout and covers loading, empty, and error states", () => {
  const s = OrdersScreen({
    load: () => Promise.resolve(ok(sampleView("complete", []))),
    onBack: noop,
  });
  expect(s.type).toBe(Page);
  expect(s.props).toHaveProperty("title", t("title"));
  expect(s.props).toHaveProperty("actions.label", t("backToHome"));
  expect(s.props).toHaveProperty("actions.onPress", noop);
  const l = body({ status: "loading" });
  expect(l.type).toBe(Card);
  expect(l.props).toHaveProperty("title", t("loadingTitle"));
  expect(l.props).toHaveProperty("children.type", Skeleton);
  const e = body({ status: "empty" });
  expect(e.type).toBe(EmptyState);
  expect(e.props).toHaveProperty("title", t("emptyTitle"));
  expect(e.props).toHaveProperty("children", t("emptyBody"));
  const f = body({
    status: "error",
    failure: { kind: "command", error: { kind: "retryable" } },
  });
  expect(f.type).toBe(EmptyState);
  expect(f.props).toHaveProperty("title", t("errorTitle"));
  expect(f.props).toHaveProperty("children", t("errorBody"));
  expect(f.props).toHaveProperty("action.label", t("retry"));
  expect(f.props).toHaveProperty("action.onPress", noop);
});

test("OrdersStateBody omits ghost stack when complete and keeps warning on empty partial failure", () => {
  const c = body({
    status: "ready",
    data: sampleView("complete", [makeRow("ord-1", "pending")]),
  });
  const cp = c.props;
  expect(c.type).toBe(Stack);
  expect(cp).toHaveProperty("children.1", []);
  expect(cp).toHaveProperty("children.2.type", Table.Root);
  expect(cp).toHaveProperty("children.2.props.caption", t("tableCaption"));
  expect(cp).toHaveProperty("children.3.props.children", t("readOnlyNotice"));
  const p = body({ status: "ready", data: sampleView("partial-failure", []) });
  const pp = p.props;
  expect(p.type).toBe(Stack);
  expect(pp).toHaveProperty("children.1.type", StatusBar);
  expect(pp).toHaveProperty("children.1.props.tone", "warning");
  expect(pp).toHaveProperty("children.1.props.children", warn);
  expect(pp).toHaveProperty("children.2.type", EmptyState);
  expect(pp).toHaveProperty("children.2.props.title", t("emptyTitle"));
  expect(pp).not.toHaveProperty("children.2.props.action");
});

test("OrdersScreen mounts into DOM with empty partial-failure ready and all badge variants", async ({
  onTestFinished,
}) => {
  await setupHost(onTestFinished);
  const seen = vi.fn<(state: OrdersScreenState) => void>();
  const empty = sampleView("partial-failure", []);
  const full = sampleView("partial-failure", [
    makeRow("ord-1", "pending"),
    makeRow("ord-2", "partial-filled"),
    makeRow("ord-3", "canceled"),
    makeRow("ord-4", "replaced"),
    makeRow("ord-5", "rejected"),
  ]);
  const loadFull = vi
    .fn<ScreenSources["orders"]>()
    .mockResolvedValueOnce(ok(full));
  act(() => {
    mountApp(
      <Stack gap="space-2">
        <QueryClientProvider client={testClient(onTestFinished)}>
          <OrdersProbe load={() => Promise.resolve(ok(empty))} onState={seen} />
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
    data: empty,
  });
  assertFullPartial(full);
  expect(loadFull).toHaveBeenCalledTimes(1);
});
