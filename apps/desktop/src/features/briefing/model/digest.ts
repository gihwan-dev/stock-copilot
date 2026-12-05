import type { BriefingEntryView, BriefingOutcome } from "../../../shared/ipc";

export type { BriefingEntryView };

export type BriefingCauseView = BriefingEntryView["causes"][0];

export type BriefingDigest = Extract<
  BriefingOutcome,
  { readonly kind: "digest" }
>["digest"];

export type BriefingCauseKind = BriefingCauseView["kind"];

export type BriefingFigure = BriefingEntryView["change"];

export type BriefingImportance = BriefingEntryView["importance"];
