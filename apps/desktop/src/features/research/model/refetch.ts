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

const unfinishedBaseMs = (
  reply: PaceReply | undefined,
): ReturnType<typeof retryableRefetchMs> | 5000 => {
  if (reply?.kind === "err") return retryableRefetchMs(reply);
  return reply?.kind === "ok" &&
    topics.some((topic) => reply.value[topic].status === "refreshing")
    ? 5000
    : 0;
};

export const researchRefetchMs = (query: {
  readonly state: QueryState<PaceReply>;
}): ReturnType<typeof pacedRefetchMs> | 60_000 | 300_000 => {
  const reply = query.state.data;
  const paced = pacedRefetchMs(query, unfinishedBaseMs(reply));
  if (paced !== 0) return paced;
  return reply?.kind === "ok" &&
    (reply.value.candidates.comparisonRows ?? []).some(
      (row) => row.data === "deferred",
    )
    ? 60_000
    : 300_000;
};
