import { expect, test } from "vitest";
import {
  comparisonRow,
  type ComparisonDataView,
} from "./dashboard-research-rows";

const parsedReason = (
  reason: "unreadableStatements" | "noShareCount" | "notCommonShare",
): ComparisonDataView | undefined =>
  comparisonRow.safeParse({
    symbol: "005387",
    displayName: "Hyundai Motor Pref",
    role: "held",
    detail: "available",
    data: reason,
    scores: null,
  }).data?.data;

test("comparisonRow keeps each factual missing reason", () => {
  expect(parsedReason("unreadableStatements")).toBe("unreadableStatements");
  expect(parsedReason("noShareCount")).toBe("noShareCount");
  expect(parsedReason("notCommonShare")).toBe("notCommonShare");
});
