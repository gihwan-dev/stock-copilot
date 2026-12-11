import type { QueryState } from "@tanstack/react-query";
import {
  retryableRefetchMs,
  type IpcFailure,
  type QuantComparisonRowView,
  type ResearchSection,
} from "../../../shared/ipc";
import type { Result } from "../../../shared/lib";
import { pacedRefetchMs } from "../../../shared/platform";

type PaceSection = Pick<ResearchSection, "status"> & {
  readonly comparisonRows?: readonly Pick<QuantComparisonRowView, "data">[];
};

type PaceView = {
  readonly holdings: PaceSection;
  readonly candidates: PaceSection;
  readonly economy: PaceSection;
};

type PaceReply = Result<PaceView, IpcFailure>;

const topics = ["holdings", "candidates", "economy"] as const;

const failedBaseMs = (
  reply: PaceReply | undefined,
): ReturnType<typeof retryableRefetchMs> =>
  reply?.kind === "err" ? retryableRefetchMs(reply) : 0;

export const researchRefetchMs = (query: {
  readonly state: QueryState<PaceReply>;
}): ReturnType<typeof pacedRefetchMs> | 60_000 | 300_000 => {
  const reply = query.state.data;
  const paced = pacedRefetchMs(query, failedBaseMs(reply));
  if (paced !== 0) return paced;
  if (reply?.kind !== "ok") return 300_000;
  if (topics.some((topic) => reply.value[topic].status === "refreshing"))
    return 5000;
  return (reply.value.candidates.comparisonRows ?? []).some(
    (row) => row.data === "deferred",
  )
    ? 60_000
    : 300_000;
};
