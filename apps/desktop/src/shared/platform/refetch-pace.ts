import type { QueryClient, QueryState } from "@tanstack/react-query";
import { retryableRefetchMs, type IpcFailure } from "../ipc";
import type { AppQueryKey, Result } from "../lib";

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

type PaceMemory = {
  readonly seen: QueryState;
  readonly ms: PacedRefetchMs;
};

type PacedQuery = { readonly state: QueryState };

const paceMemory = new WeakMap<PacedQuery, PaceMemory>();

const grown = (previous: PaceStepMs, base: PaceBaseMs): PaceStepMs => {
  const doubled = doubledMs[previous];
  return base > doubled ? base : doubled;
};

export const pacedRefetchMs = (
  query: PacedQuery,
  base: PaceBaseMs | 0,
): PacedRefetchMs => {
  if (base === 0) {
    paceMemory.delete(query);
    return 0;
  }
  const previous = paceMemory.get(query);
  if (previous?.seen.dataUpdateCount === query.state.dataUpdateCount)
    return previous.ms === 0 ? base : previous.ms;
  const ms =
    previous === undefined || previous.ms === 0
      ? base
      : grown(previous.ms, base);
  paceMemory.set(query, { seen: query.state, ms });
  return ms;
};

export const retryPacedRefetchMs = <T>(query: {
  readonly state: QueryState<Result<T, IpcFailure>>;
}): PacedRefetchMs =>
  pacedRefetchMs(query, retryableRefetchMs(query.state.data));

export const forgetPace = (
  client: Readonly<QueryClient>,
  keys: readonly AppQueryKey[],
): void => {
  keys.forEach((queryKey) => {
    client
      .getQueryCache()
      .findAll({ queryKey })
      .forEach((query) => {
        paceMemory.set(query, { seen: query.state, ms: 0 });
      });
  });
};
