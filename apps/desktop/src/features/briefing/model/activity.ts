import { useQuery } from "@tanstack/react-query";
import {
  activityRefreshMs,
  type ActivityRefreshMs,
  type DataJob,
  type JobActivityView,
  type JobRunClient,
} from "../../../shared/ipc";
import { queryKeys } from "../../../shared/lib";

export type BriefingActivity = "idle" | "updating";

const briefingJobs: readonly DataJob[] = [
  "morning-briefing",
  "closing-review",
  "pre-us-market-check",
];

export const briefingActivity = (
  view: JobActivityView | undefined,
): BriefingActivity =>
  view?.jobs.some(
    (row) => briefingJobs.includes(row.job) && row.activity !== "idle",
  ) === true
    ? "updating"
    : "idle";

export const useBriefingActivity = (
  load: JobRunClient["load"],
): BriefingActivity => {
  const query = useQuery({
    queryKey: [...queryKeys.status, "activity"],
    queryFn: load,
    refetchInterval: (current): ActivityRefreshMs =>
      activityRefreshMs(current.state.data),
  });
  return briefingActivity(
    query.data?.kind === "ok" ? query.data.value : undefined,
  );
};
