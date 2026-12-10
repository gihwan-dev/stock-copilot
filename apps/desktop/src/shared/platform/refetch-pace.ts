import type { QueryState } from "@tanstack/react-query";
import { parseCount, type Count } from "../lib";

type PaceBaseMs = 2000 | 5000 | 10_000 | 15_000;

type PaceStepMs =
  | PaceBaseMs
  | 4000
  | 8000
  | 16_000
  | 20_000
  | 30_000
  | 32_000
  | 40_000
  | 60_000;

export type PacedRefetchMs = PaceStepMs | 0;

const doubledMs = {
  2000: 4000,
  4000: 8000,
  5000: 10_000,
  8000: 16_000,
  10_000: 20_000,
  15_000: 30_000,
  16_000: 32_000,
  20_000: 40_000,
  30_000: 60_000,
  32_000: 60_000,
  40_000: 60_000,
  60_000: 60_000,
} as const satisfies Readonly<Record<PaceStepMs, PaceStepMs>>;

type PaceReason = "failure" | "pending";

type PaceMemory = {
  readonly seen: Count;
  readonly reason: PaceReason;
  readonly base: PaceBaseMs;
  readonly ms: PaceStepMs;
};

type PacedQuery = { readonly state: QueryState };

const paceMemory = new WeakMap<PacedQuery, PaceMemory>();

const nextStep = (
  previous: PaceMemory | undefined,
  next: Omit<PaceMemory, "ms">,
): PaceStepMs => {
  if (previous?.base !== next.base || previous.reason !== next.reason)
    return next.base;
  return previous.seen === next.seen ? previous.ms : doubledMs[previous.ms];
};

export const pacedRefetchMs = (
  query: PacedQuery,
  base: PaceBaseMs | 0,
  reason: PaceReason,
): PacedRefetchMs => {
  const seen = parseCount(query.state.dataUpdateCount);
  if (base === 0 || seen.kind === "err") {
    paceMemory.delete(query);
    return base;
  }
  const next = { seen: seen.value, reason, base };
  const ms = nextStep(paceMemory.get(query), next);
  paceMemory.set(query, { ...next, ms });
  return ms;
};
