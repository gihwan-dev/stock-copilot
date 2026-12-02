import type {
  AiSettings,
  AiTaskSetting,
  BudgetPercent,
  ConfigPathText,
  IpcFailure,
} from "../../../shared/ipc";
import type { Result } from "../../../shared/lib";

export type AiReply = Result<AiSettings, IpcFailure>;

export type AiChange =
  | { readonly kind: "task"; readonly setting: AiTaskSetting }
  | { readonly kind: "budget"; readonly percent: BudgetPercent }
  | { readonly kind: "config"; readonly path: ConfigPathText | null };

export type SaveState = "idle" | "pending" | "saved" | "failed";

export type AiSaveNotice = SaveState | "model-refused";

export const aiNotice = (
  state: SaveState,
  change: AiChange | undefined,
  reply: AiReply | undefined,
): AiSaveNotice =>
  state === "failed" &&
  change?.kind === "task" &&
  reply?.kind === "err" &&
  reply.error.kind === "command" &&
  reply.error.error.kind === "user-fixable"
    ? "model-refused"
    : state;
