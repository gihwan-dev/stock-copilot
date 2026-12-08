import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { wire, wireOutcome, type IpcFailure } from "./schema";
import { settleWeeklyReview } from "./weekly-review-schema";
import type { WeeklyReviewView } from "./weekly-review-views";

export type {
  WeeklyFindingKind,
  WeeklyFindingView,
  WeeklyNarrativeStatus,
  WeeklyReviewCardView,
  WeeklyReviewView,
  WeeklySecurityType,
} from "./weekly-review-views";

export const getWeeklyReview = (): Promise<
  Result<WeeklyReviewView, IpcFailure>
> =>
  settleCall(commands.getBriefings({ scope: "weekly-review" }), (outcome) => {
    if (outcome.status === "error") {
      return settleWeeklyReview(wireOutcome(outcome));
    }
    return settleWeeklyReview({
      status: "ok",
      data: wire(outcome.data.weekly_review ?? null),
    });
  });
