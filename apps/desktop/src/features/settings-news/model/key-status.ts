import type { KeyCheck, KeyCheckResult } from "../../../shared/ipc";
import type { Timestamp } from "../../../shared/lib";
import type { KeyAction } from "./key-saver";
import type { SaveState } from "./news";

export type ConnectionLine =
  | { readonly kind: "hidden" }
  | { readonly kind: "checking" }
  | { readonly kind: "unchecked" }
  | {
      readonly kind: "result";
      readonly result: KeyCheckResult;
      readonly checkedAt: Timestamp;
    };

export const connectionLine = (
  presence: "set" | "unset",
  check: KeyCheck | null | undefined,
  state: SaveState,
): ConnectionLine => {
  if (state === "pending") return { kind: "checking" };
  if (presence === "unset") return { kind: "hidden" };
  if (check === null || check === undefined) return { kind: "unchecked" };
  return { kind: "result", result: check.result, checkedAt: check.checked_at };
};

export type RequestNotice = "none" | "save-failed" | "check-failed";

export const requestNotice = (
  state: SaveState,
  action: KeyAction,
): RequestNotice => {
  if (state !== "failed") return "none";
  return action === "save" ? "save-failed" : "check-failed";
};
