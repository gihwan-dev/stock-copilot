import type { ChatTurnStatus } from "../../../shared/ipc";

export type ReplyPhase =
  | "streaming"
  | "done"
  | "cancelled"
  | "interrupted"
  | "rate-limited"
  | "failed";

export const phaseOf = (status: ChatTurnStatus | undefined): ReplyPhase => {
  switch (status) {
    case "completed":
      return "done";
    case "cancelled":
      return "cancelled";
    case "interrupted":
      return "interrupted";
    case "rate-limited":
      return "rate-limited";
    case "failed":
      return "failed";
    case "in-progress":
    case undefined:
      return "streaming";
  }
};
