import { QueryClient, type QueryState } from "@tanstack/react-query";
import { expect, test } from "vitest";
import type {
  IpcFailure,
  QuantComparisonRowView,
  ResearchSection,
} from "../../../shared/ipc";
import { err, ok, type Result } from "../../../shared/lib";
import { researchRefetchMs } from "./refetch";

type Section = Pick<ResearchSection, "status"> & {
  readonly comparisonRows?: readonly Pick<QuantComparisonRowView, "data">[];
};

type Reply = Result<
  {
    readonly holdings: Section;
    readonly candidates: Section;
    readonly economy: Section;
  },
  IpcFailure
>;

const paceKey = ["refetch-pace"] as const;

const paces = (
  replies: readonly Reply[],
): Promise<readonly ReturnType<typeof researchRefetchMs>[]> => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return replies.reduce<
    Promise<readonly ReturnType<typeof researchRefetchMs>[]>
  >(async (prior, reply) => {
    const earlier = await prior;
    const data = await client.query({
      queryKey: paceKey,
      queryFn: (): Promise<Reply> => Promise.resolve(reply),
      staleTime: 0,
    });
    expect(data).toStrictEqual(reply);
    const query: { readonly state: QueryState<Reply> } | undefined = client
      .getQueryCache()
      .find<Reply>({ queryKey: paceKey });
    if (query === undefined) return expect.unreachable();
    const ms = researchRefetchMs(query);
    expect(researchRefetchMs(query)).toBe(ms);
    return [...earlier, ms];
  }, Promise.resolve([]));
};

const ready: Section = { status: "ready" };

const research = (
  holdings: Section,
  candidates: Section,
  economy: Section,
): Reply => ok({ holdings, candidates, economy });

const refreshing = research(ready, ready, { status: "refreshing" });
const deferred = research(
  ready,
  {
    status: "ready",
    comparisonRows: [{ data: "scored" }, { data: "deferred" }],
  },
  ready,
);
const settled = research(
  ready,
  {
    status: "ready",
    comparisonRows: [{ data: "scored" }],
  },
  { status: "failed" },
);
const retryable = err<IpcFailure>({ kind: "timeout" });
const permanent = err<IpcFailure>({
  kind: "command",
  error: { kind: "bug" },
});

test("researchRefetchMs backs off only failures, polls refreshing sections every 5 seconds and keeps the normal 60 and 300 second polls once settled", async () => {
  expect(
    await paces([
      retryable,
      retryable,
      retryable,
      refreshing,
      refreshing,
      refreshing,
      retryable,
      deferred,
      settled,
      permanent,
      research({ status: "refreshing" }, ready, ready),
      retryable,
      retryable,
      research(ready, { status: "refreshing" }, ready),
    ]),
  ).toStrictEqual([
    2000, 4000, 8000, 5000, 5000, 5000, 2000, 60_000, 300_000, 300_000, 5000,
    2000, 4000, 5000,
  ]);
});
