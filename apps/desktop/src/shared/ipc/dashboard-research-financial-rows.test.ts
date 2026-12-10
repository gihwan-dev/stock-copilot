import { expect, test } from "vitest";
import { comparisonRow } from "./dashboard-research-rows";

test("comparisonRow keeps a financial company's statement layout reason", () => {
  const row = comparisonRow.safeParse({
    symbol: "105560",
    displayName: "KB Financial",
    role: "candidate",
    detail: "available",
    data: "financialFormat",
    scores: null,
  });
  expect(row.success).toBe(true);
  expect(row.data?.data).toBe("financialFormat");
});
