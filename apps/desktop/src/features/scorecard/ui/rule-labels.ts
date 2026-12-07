import type { RuleParts } from "../../../shared/ipc";
import type { UiText } from "../../../shared/lib";
import { scorecardText } from "../messages";

export type Direction = RuleParts["score"]["direction"];

export const directionText = (direction: Direction): UiText => {
  switch (direction) {
    case "buy":
      return scorecardText("scorecard.ruleBuy", "ko");
    case "sell":
      return scorecardText("scorecard.ruleSell", "ko");
  }
};

export const horizonText = (
  horizon: RuleParts["horizon"]["horizon"],
): UiText => {
  switch (horizon) {
    case "5":
      return scorecardText("scorecard.ruleHorizon5", "ko");
    case "20":
      return scorecardText("scorecard.ruleHorizon20", "ko");
    case "60":
      return scorecardText("scorecard.ruleHorizon60", "ko");
  }
};

export const groupText = (group: RuleParts["response"]["group"]): UiText => {
  switch (group) {
    case "executed":
      return scorecardText("scorecard.ruleExecuted", "ko");
    case "skipped":
      return scorecardText("scorecard.ruleSkipped", "ko");
    case "unanswered":
      return scorecardText("scorecard.ruleUnanswered", "ko");
  }
};

type SummaryLabels = {
  readonly stock: UiText;
  readonly excess: UiText;
  readonly mae: UiText;
  readonly interval: UiText;
};

export const summaryLabels = (direction: Direction): SummaryLabels => {
  switch (direction) {
    case "buy":
      return {
        stock: scorecardText("scorecard.ruleBuyStock", "ko"),
        excess: scorecardText("scorecard.ruleBuyExcess", "ko"),
        mae: scorecardText("scorecard.ruleBuyMae", "ko"),
        interval: scorecardText("scorecard.ruleBuyInterval", "ko"),
      };
    case "sell":
      return {
        stock: scorecardText("scorecard.ruleSellStock", "ko"),
        excess: scorecardText("scorecard.ruleSellExcess", "ko"),
        mae: scorecardText("scorecard.ruleSellMae", "ko"),
        interval: scorecardText("scorecard.ruleSellInterval", "ko"),
      };
  }
};
