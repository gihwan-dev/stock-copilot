import { expect, test } from "vitest";
import { comparisonRow } from "./dashboard-research-rows";

test("comparisonRow keeps rows read too late apart from read failures", () => {
  const row = comparisonRow.safeParse({
    symbol: "000660",
    displayName: "SK hynix",
    role: "candidate",
    detail: "available",
    data: "deferred",
    scores: null,
  });
  expect(row.success).toBe(true);
  expect(row.data?.data).toBe("deferred");
  expect(row.data?.scores).toBeNull();
});
