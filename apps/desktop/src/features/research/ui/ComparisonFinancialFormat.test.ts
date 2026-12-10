import { expect, test } from "vitest";
import { researchText } from "../messages";
import { missingDataLabels } from "./ComparisonReviewCells";

test("a financial company's layout reason is not shown as missing filings", () => {
  expect(missingDataLabels.financialFormat).toBe(
    researchText.dataFinancialFormat,
  );
  expect(missingDataLabels.financialFormat).not.toBe(
    researchText.dataNoFinancials,
  );
});
