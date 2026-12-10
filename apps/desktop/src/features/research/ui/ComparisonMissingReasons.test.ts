import { expect, test } from "vitest";
import { researchText } from "../messages";
import { missingDataLabels } from "./ComparisonReviewCells";

test("each factual missing reason has its own label instead of missing filings", () => {
  expect(missingDataLabels.unreadableStatements).toBe(
    researchText.dataUnreadableStatements,
  );
  expect(missingDataLabels.noShareCount).toBe(researchText.dataNoShareCount);
  expect(missingDataLabels.notCommonShare).toBe(
    researchText.dataNotCommonShare,
  );
  const reasons = [
    missingDataLabels.noFinancials,
    missingDataLabels.financialFormat,
    missingDataLabels.unreadableStatements,
    missingDataLabels.noShareCount,
    missingDataLabels.notCommonShare,
  ];
  expect(new Set(reasons).size).toBe(reasons.length);
});
