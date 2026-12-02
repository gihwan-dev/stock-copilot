import type {
  BriefingCauseView,
  BriefingEntryView,
  BriefingOutcome,
} from "../../../shared/ipc";

export type { BriefingCauseView, BriefingEntryView };

export type BriefingDigest = Extract<
  BriefingOutcome,
  { readonly kind: "digest" }
>["digest"];

export type BriefingCauseKind = BriefingCauseView["kind"];

export type BriefingFigure = BriefingEntryView["change"];

export type BriefingImportance = BriefingEntryView["importance"];
