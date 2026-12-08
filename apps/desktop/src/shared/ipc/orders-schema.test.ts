import { expect, test } from "vitest";
import { statusIpcText } from "./messages";
import { settleOrderHistory } from "./orders-schema";
import { wireOutcome } from "./schema";
import { settleStatus } from "./status-schema";

const sampleOrderHistoryPayload = {
  recorded_at: "2026-11-25T10:15:00+09:00",
  rows: [],
  order_history: {
    recorded_at: "2026-11-25T10:15:00+09:00",
    refresh: "complete",
    rows: [
      {
        id: "ord-20261125-001",
        ordered_at: "2026-11-25T09:30:00+09:00",
        symbol: "005930",
        name: "Samsung",
        side: "buy",
        quantity: "3",
        filled_quantity: "3",
        price: { amount: "71200", currency: "KRW" },
        filled_amount: { amount: "213600", currency: "KRW" },
        status: "filled",
        progress: "filled",
        filled_at: "2026-11-25T09:30:12+09:00",
      },
      {
        id: "ord-20261125-002",
        ordered_at: "2026-11-25T10:10:00+09:00",
        symbol: "207940",
        name: "Bio",
        side: "sell",
        quantity: "1",
        filled_quantity: "0",
        price: { amount: "800000", currency: "KRW" },
        filled_amount: null,
        status: "pending",
        progress: "unfilled",
        filled_at: null,
      },
    ],
  },
};

test("parses the orders scope response from get_transactions", () => {
  const settled = settleOrderHistory(
    wireOutcome({ status: "ok", data: sampleOrderHistoryPayload }),
  );
  expect(settled.kind).toBe("ok");
  if (settled.kind !== "ok") return;
  expect(settled.value.refresh).toBe("complete");
  expect(settled.value.rows).toHaveLength(2);
  expect(settled.value.rows[0]?.status).toBe("filled");
  expect(settled.value.rows[1]?.status).toBe("pending");
});

test("rejects unknown fields on order history responses", () => {
  const settled = settleOrderHistory(
    wireOutcome({
      status: "ok",
      data: {
        ...sampleOrderHistoryPayload,
        order_history: {
          ...sampleOrderHistoryPayload.order_history,
          extra: "unexpected",
        },
      },
    }),
  );
  expect(settled.kind).toBe("err");
});

test("parses order_reconciliation issues and localized check record", () => {
  const settled = settleStatus(
    wireOutcome({
      status: "ok",
      data: {
        ai_runtime: "ready",
        ai_resumes_at: null,
        sources: [],
        records: [
          {
            id: "rec-1",
            at: "2026-11-25T10:15:00+09:00",
            check: "order-reconciliation",
            detail: "order-reconciliation-mismatched",
          },
        ],
        order_reconciliation: {
          status: "mismatched",
          checked_at: "2026-11-25T10:15:00+09:00",
          issues: [
            {
              kind: "accepted-but-missing",
              client_order_id: "cli-001",
              broker_order_id: "ord-999",
            },
            {
              kind: "content-mismatch",
              client_order_id: "cli-002",
              broker_order_id: "ord-998",
            },
          ],
        },
      },
    }),
  );
  expect(settled.kind).toBe("ok");
  if (settled.kind !== "ok") return;
  const rec = settled.value.orderReconciliation;
  expect(rec).toMatchObject({
    status: "mismatched",
    issues: [
      { orderId: "ord-999" },
      { detail: statusIpcText("reconciliation.content-mismatch", "ko") },
    ],
  });
  expect(settled.value.records).toMatchObject([
    { check: statusIpcText("check.order-reconciliation", "ko") },
  ]);
});
