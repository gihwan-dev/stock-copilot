import type { Result } from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { wireOutcome, type IpcFailure } from "./schema";
import { settleWeeklyReview } from "./weekly-review-schema";
import type { WeeklyReviewView } from "./weekly-review-views";

export const getWeeklyReview = (): Promise<Result<WeeklyReviewView, IpcFailure>> =>
  settleCall(commands.getWeeklyReview(), (outcome) =>
    settleWeeklyReview(wireOutcome(outcome)),
  );
