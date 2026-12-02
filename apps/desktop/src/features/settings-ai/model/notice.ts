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

export type AiSaveNotice = SaveState | "model-refused" | "save-blocked";

const blocked = (
  change: AiChange | undefined,
  reply: AiReply,
): "failed" | "save-blocked" =>
  change?.kind !== "config" &&
  reply.kind === "err" &&
  reply.error.kind === "command" &&
  reply.error.error.kind === "user-fixable"
    ? "save-blocked"
    : "failed";

export const aiNotice = (
  state: SaveState,
  change: AiChange | undefined,
  reply: AiReply | undefined,
): AiSaveNotice => {
  if (reply === undefined) return state;
  switch (state) {
    case "idle":
    case "pending":
      return state;
    case "failed":
      return blocked(change, reply);
    case "saved":
      return reply.kind === "ok" && reply.value.model_notice === "refused"
        ? "model-refused"
        : "saved";
  }
};

export type StoredModelNotice = "moved" | "none";

export const storedModelNotice = (settings: AiSettings): StoredModelNotice =>
  settings.model_notice === "moved" ? "moved" : "none";
