import type { EntityId, InputValue, Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import type {
  RuleScorecardView,
  RuleSignalExportSummaryView,
} from "./rule-views";
import {
  settleRuleScorecard,
  settleRuleSignalExport,
} from "./rule-scorecard-schema";
import { wireOutcome, type IpcFailure } from "./schema";
import { settleSkip } from "./signals-schema";

export const skipSignalOccurrence = (
  card: EntityId,
  snapshot: EntityId,
  reason: InputValue,
): Promise<Result<"recorded", IpcFailure>> =>
  settleCall(
    commands.skipSignalOccurrence({ symbol: card, snapshot, reason }),
    (outcome) => settleSkip(wireOutcome(outcome)),
  );

export const getRuleScorecard = (): Promise<
  Result<RuleScorecardView, IpcFailure>
> =>
  settleCall(commands.getRuleSignalScorecard({ scope: "all" }), (outcome) =>
    settleRuleScorecard(wireOutcome(outcome)),
  );

export const exportRuleSignals = (): Promise<
  Result<RuleSignalExportSummaryView, IpcFailure>
> =>
  settleCall(
    commands.getRuleSignalScorecard({ scope: "export-rule-signals" }),
    (outcome) => settleRuleSignalExport(wireOutcome(outcome)),
  );
