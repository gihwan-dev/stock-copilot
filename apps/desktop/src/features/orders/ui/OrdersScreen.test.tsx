import { expect, test } from "vitest";
import {
  Card,
  EmptyState,
  Grid,
  GridItem,
  Page,
  Skeleton,
  Stack,
  StatusBar,
  Table,
  Text,
} from "../../../shared/ds";
import type { OrderHistoryView } from "../../../shared/ipc";
import {
  parseEntityId,
  parseFreeText,
  parseMoney,
  parseQuantity,
  parseTicker,
  parseTimestamp,
  text,
} from "../../../shared/lib";
import { ordersText } from "../messages";
import { OrdersScreen } from "./OrdersScreen";
import { OrdersStateBody } from "./OrdersViewParts";

const must = <T,>(
  parsed: { readonly kind: "ok"; readonly value: T } | { readonly kind: "err" },
): T => {
  if (parsed.kind !== "ok") return expect.unreachable();
  return parsed.value;
};

const sampleView = (
  refresh: OrderHistoryView["refresh"],
): OrderHistoryView => ({
  recordedAt: must(parseTimestamp("2026-11-25T10:15:00+09:00")),
  refresh,
  rows: [
    {
      id: must(parseEntityId("ord-1")),
      orderedAt: must(parseTimestamp("2026-11-25T09:30:00+09:00")),
      symbol: must(parseTicker("005930")),
      name: must(parseFreeText(text("nav.dashboard", "ko"))),
      side: "buy",
      quantity: must(parseQuantity("3")),
      filledQuantity: must(parseQuantity("3")),
      price: must(parseMoney("71200", "KRW")),
      filledAmount: must(parseMoney("213600", "KRW")),
      status: "filled",
      progress: "filled",
      filledAt: must(parseTimestamp("2026-11-25T09:30:12+09:00")),
    },
    {
      id: must(parseEntityId("ord-2")),
      orderedAt: must(parseTimestamp("2026-11-25T10:10:00+09:00")),
      symbol: must(parseTicker("207940")),
      name: must(parseFreeText(text("nav.briefing", "ko"))),
      side: "sell",
      quantity: must(parseQuantity("1")),
      filledQuantity: must(parseQuantity("0")),
      price: must(parseMoney("800000", "KRW")),
      filledAmount: undefined,
      status: "pending",
      progress: "unfilled",
      filledAt: undefined,
    },
  ],
});

test("OrdersScreen wraps the page in fill layout with read-only back action", () => {
  const onBack = (): void => undefined;
  const page = OrdersScreen({
    load: () => Promise.resolve({ kind: "ok", value: sampleView("complete") }),
    onBack,
  });
  expect(page).toMatchObject({
    type: Page,
    props: {
      layout: "fill",
      title: ordersText("title", "ko"),
      actions: { label: ordersText("backToHome", "ko"), onPress: onBack },
    },
  });
});

test("OrdersStateBody covers loading, empty, and error states", () => {
  const retry = (): void => undefined;
  expect(OrdersStateBody({ view: { status: "loading" }, retry })).toMatchObject(
    {
      type: Card,
      props: {
        title: ordersText("loadingTitle", "ko"),
        children: { type: Skeleton },
      },
    },
  );
  expect(OrdersStateBody({ view: { status: "empty" }, retry })).toMatchObject({
    type: EmptyState,
    props: {
      title: ordersText("emptyTitle", "ko"),
      children: ordersText("emptyBody", "ko"),
    },
  });
  expect(
    OrdersStateBody({
      view: {
        status: "error",
        failure: { kind: "command", error: { kind: "retryable" } },
      },
      retry,
    }),
  ).toMatchObject({
    type: EmptyState,
    props: {
      title: ordersText("errorTitle", "ko"),
      action: { label: ordersText("retry", "ko"), onPress: retry },
    },
  });
});

test("OrdersStateBody renders ready table with partial refresh warning and read-only notice", () => {
  const ready = OrdersStateBody({
    view: { status: "ready", data: sampleView("partial-failure") },
    retry: (): void => undefined,
  });
  expect(ready).toMatchObject({
    type: Grid,
    props: {
      layout: "fill-row",
      children: {
        type: GridItem,
        props: {
          span: 12,
          children: {
            type: Card,
            props: {
              layout: "fill",
              children: {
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
                    {
                      type: Table.Root,
                      props: { caption: ordersText("tableCaption", "ko") },
                    },
                    {
                      type: Text,
                      props: { children: ordersText("readOnlyNotice", "ko") },
                    },
                  ],
                },
              },
            },
          },
        },
      },
    },
  });
});
