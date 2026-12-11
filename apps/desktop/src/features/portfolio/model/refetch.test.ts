import { QueryClient, type QueryState } from "@tanstack/react-query";
import { expect, test } from "vitest";
import type {
  AllocationView,
  HoldingStopReading,
  IpcFailure,
  PerformanceLine,
} from "../../../shared/ipc";
import { err, ok, type Result } from "../../../shared/lib";
import {
  allocationRefetchMs,
  holdingStopsRefetchMs,
  performanceRefetchMs,
} from "./refetch";

const paceKey = ["refetch-pace"] as const;

const timeout: IpcFailure = { kind: "timeout" };
const bug: IpcFailure = { kind: "command", error: { kind: "bug" } };

const paces = <T, M>(
  replies: readonly T[],
  pace: (query: { readonly state: QueryState<T> }) => M,
): Promise<readonly M[]> => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return replies.reduce<Promise<readonly M[]>>(async (prior, reply) => {
    const earlier = await prior;
    const data = await client.query({
      queryKey: paceKey,
      queryFn: (): Promise<T> => Promise.resolve(reply),
      staleTime: 0,
    });
    expect(data).toStrictEqual(reply);
    const query = client.getQueryCache().find<T>({ queryKey: paceKey });
    if (query === undefined) return expect.unreachable();
    const ms = pace(query);
    expect(pace(query)).toBe(ms);
    return [...earlier, ms];
  }, Promise.resolve([]));
};

type Allocation = Result<Pick<AllocationView, "sectorRefresh">, IpcFailure>;

const sectors = (sectorRefresh: AllocationView["sectorRefresh"]): Allocation =>
  ok({ sectorRefresh });

test("allocationRefetchMs keeps the constant 2 second poll for sector refresh and retryable failures because the read is local, and stops once settled or on permanent failure", async () => {
  const pending = sectors("pending");
  const failed: Allocation = err(timeout);
  expect(
    await paces(
      [
        pending,
        failed,
        pending,
        failed,
        pending,
        failed,
        pending,
        sectors("settled"),
        failed,
        err(bug),
      ],
      allocationRefetchMs,
    ),
  ).toStrictEqual([2000, 2000, 2000, 2000, 2000, 2000, 2000, 0, 2000, 0]);
});

type Stops = Result<
  {
    readonly rows: readonly {
      readonly reading: Pick<HoldingStopReading, "kind">;
    }[];
  },
  IpcFailure
>;

const stops = (kind: HoldingStopReading["kind"]): Stops =>
  ok({ rows: [{ reading: { kind: "ready" } }, { reading: { kind } }] });

test("holdingStopsRefetchMs backs off from 15 seconds across failures and delayed rows and stops once no row is delayed", async () => {
  expect(
    await paces(
      [
        err(timeout),
        err(bug),
        stops("delayed"),
        stops("unavailable"),
        stops("delayed"),
      ],
      holdingStopsRefetchMs,
    ),
  ).toStrictEqual([15_000, 30_000, 60_000, 0, 15_000]);
});

type Performance = Result<
  { readonly lines: readonly Pick<PerformanceLine, "status">[] },
  IpcFailure
>;

const performance = (
  statuses: readonly PerformanceLine["status"][],
): Performance => ok({ lines: statuses.map((status) => ({ status })) });

test("performanceRefetchMs keeps the constant 2 second, 10 second, and 10 minute polls because it only reads stored progress", async () => {
  expect(
    await paces(
      [
        performance(["ready", "calculating", "waiting"]),
        performance(["calculating"]),
        performance(["waiting", "ready"]),
        performance(["waiting"]),
        performance(["ready"]),
        performance(["calculating"]),
        err(timeout),
        performance(["waiting"]),
      ],
      performanceRefetchMs,
    ),
  ).toStrictEqual([2000, 2000, 10_000, 10_000, 600_000, 2000, 600_000, 10_000]);
});
