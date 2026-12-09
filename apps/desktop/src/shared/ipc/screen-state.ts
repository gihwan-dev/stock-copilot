import type { Result } from "../lib";
import type { IpcFailure } from "./schema";

export type ScreenState<T> =
  | { readonly status: "loading" }
  | { readonly status: "empty" }
  | { readonly status: "error"; readonly failure: IpcFailure }
  | { readonly status: "ready"; readonly data: T };

export type Fill = "empty" | "filled";

const retryRefreshMs = 2000;
const stoppedRefreshMs = 0;

export type RetryableRefetchMs =
  typeof retryRefreshMs | typeof stoppedRefreshMs;

export const retryableRefetchMs = <T>(
  result: Result<T, IpcFailure> | undefined,
): RetryableRefetchMs => {
  if (result?.kind !== "err") return stoppedRefreshMs;
  const failure = result.error;
  if (failure.kind === "timeout" || failure.kind === "framework") {
    return retryRefreshMs;
  }
  if (failure.kind === "command" && failure.error.kind === "retryable") {
    return retryRefreshMs;
  }
  return stoppedRefreshMs;
};

type BackgroundRefetchPhase = "idle" | "fetching";

const isErrorResult = <T>(
  result: Result<T, IpcFailure> | undefined,
): "yes" | "no" => {
  if (result?.kind !== "err") return "no";
  if (
    result.error.kind === "command" &&
    result.error.error.kind === "no-data"
  ) {
    return "no";
  }
  return "yes";
};

export const retryRefetchPhase = <T>(
  fetchStatus: "fetching" | "paused" | "idle",
  result: Result<T, IpcFailure> | undefined,
): BackgroundRefetchPhase =>
  fetchStatus === "fetching" && isErrorResult(result) === "yes"
    ? "fetching"
    : "idle";

export const toScreenState = <T>(
  result: Result<T, IpcFailure> | undefined,
  fill: (data: T) => Fill,
): ScreenState<T> => {
  if (result === undefined) return { status: "loading" };
  if (result.kind === "err") {
    const failure = result.error;
    return failure.kind === "command" && failure.error.kind === "no-data"
      ? { status: "empty" }
      : { status: "error", failure };
  }
  return fill(result.value) === "empty"
    ? { status: "empty" }
    : { status: "ready", data: result.value };
};
