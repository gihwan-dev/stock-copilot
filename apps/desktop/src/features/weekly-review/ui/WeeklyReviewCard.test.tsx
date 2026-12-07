import { expect, test } from "vitest";
import { toScreenState, type WeeklyReviewView } from "../../../shared/ipc";
import { err, ok } from "../../../shared/lib";
import { weeklyReviewText } from "../messages";
import { WeeklyReviewCard } from "./WeeklyReviewCard";

const fillOf = (data: WeeklyReviewView): "empty" | "filled" =>
  data.status === "empty" ? "empty" : "filled";

test("toScreenState treats empty and no-data weekly review as empty", () => {
  expect(
    toScreenState(ok<WeeklyReviewView>({ status: "empty" }), fillOf),
  ).toStrictEqual({ status: "empty" });
  expect(
    toScreenState(err({ kind: "command", error: { kind: "no-data" } }), fillOf),
  ).toStrictEqual({ status: "empty" });
  expect(
    toScreenState(
      err({ kind: "command", error: { kind: "retryable" } }),
      fillOf,
    ).status,
  ).toBe("error");
});

test("WeeklyReviewCard is exported and messages cover every status", () => {
  expect(typeof WeeklyReviewCard).toBe("function");
  expect(weeklyReviewText("weeklyReview.title", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.emptyTitle", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.clearBadge", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.attentionBadge", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.unavailableBadge", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.scorecardRefreshed", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.scorecardFailed", "ko")).toBeTruthy();
  expect(weeklyReviewText("weeklyReview.narrativeInterrupted", "ko")).toBeTruthy();
});
