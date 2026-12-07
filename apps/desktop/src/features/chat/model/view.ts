import type { ChatChangeTopic, ChatFailureReason } from "../../../shared/ipc";
import {
  foldFreeText,
  type EntityId,
  type ExternalUrl,
  type FreeText,
  type FreeTextFold,
  type Quote,
} from "../../../shared/lib";
import type { AssistantReply, Transcript } from "./transcript";

export type PanelState =
  "empty" | "looking-up" | "streaming" | "failed" | "idle";

const settledStates = {
  done: "idle",
  cancelled: "idle",
  failed: "failed",
  interrupted: "failed",
  "rate-limited": "failed",
} as const;

export const panelState = (transcript: Transcript): PanelState => {
  const last = transcript.exchanges.at(-1);
  if (last === undefined) return "empty";
  if (last.reply.phase !== "streaming") return settledStates[last.reply.phase];
  return last.reply.tool === undefined ? "streaming" : "looking-up";
};

export const streamingTurn = (transcript: Transcript): EntityId | undefined => {
  const last = transcript.exchanges.at(-1);
  return last?.reply.phase === "streaming" ? last.turn : undefined;
};

export const linkVerdict = (
  reply: AssistantReply,
  url: ExternalUrl,
): "allow" | "deny" =>
  reply.sources.some((source) => source.url === url) ? "allow" : "deny";

export const replyFold = (text: FreeText): FreeTextFold =>
  foldFreeText(text, 4);

export type ResendOffer =
  | {
      readonly kind: "offer";
      readonly question: FreeText;
      readonly quotes: readonly Quote[];
    }
  | { readonly kind: "repeats"; readonly changes: readonly ChatChangeTopic[] }
  | { readonly kind: "unsure"; readonly changes: readonly ChatChangeTopic[] }
  | { readonly kind: "none" };

const failureRemedies = {
  isolation: "guide",
  "forbidden-tool": "guide",
  connection: "guide",
  credential: "guide",
  "invalid-response": "resend",
  storage: "resend",
  "empty-message": "guide",
  "too-long": "guide",
  busy: "resend",
} as const satisfies Record<ChatFailureReason, "resend" | "guide">;

const remedyOf = (reply: AssistantReply): "resend" | "guide" => {
  switch (reply.phase) {
    case "interrupted":
      return "resend";
    case "failed":
      return reply.failure === undefined
        ? "resend"
        : failureRemedies[reply.failure];
    case "streaming":
    case "done":
    case "cancelled":
    case "rate-limited":
      return "guide";
  }
};

const noResend: ResendOffer = { kind: "none" };

export const resendOffer = (transcript: Transcript): ResendOffer => {
  const last = transcript.exchanges.at(-1);
  if (
    last?.reply.origin !== "live" ||
    last.question === "" ||
    remedyOf(last.reply) !== "resend"
  )
    return noResend;
  if (last.reply.changes.length > 0)
    return { kind: "repeats", changes: last.reply.changes };
  if (last.reply.attempted.length > 0)
    return { kind: "unsure", changes: last.reply.attempted };
  return { kind: "offer", question: last.question, quotes: last.quotes ?? [] };
};
