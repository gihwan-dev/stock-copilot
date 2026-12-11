import type { QueryState } from "@tanstack/react-query";
import { expect, test } from "vitest";
import type { IpcFailure } from "../shared/ipc";
import { err, ok, queryKeys, type Result } from "../shared/lib";
import {
  detach,
  pacedRefetchMs,
  retryPacedRefetchMs,
} from "../shared/platform";
import { createAppQueryClient } from "./query";

type Reply = Result<"ready", IpcFailure>;
type Client = ReturnType<typeof createAppQueryClient>;
type Paced = { readonly state: QueryState<Reply> };
type Base = Parameters<typeof pacedRefetchMs>[1];
type Step = { readonly reply: Reply; readonly base: Base };

const failed: Reply = err({ kind: "timeout" });
const broken: Reply = err({ kind: "command", error: { kind: "bug" } });
const settled: Reply = ok("ready");

const answer = async (
  client: Client,
  reply: Reply,
): Promise<Paced | undefined> => {
  const data = await client.query({
    queryKey: queryKeys.briefings,
    queryFn: (): Promise<Reply> => Promise.resolve(reply),
    staleTime: 0,
  });
  expect(data).toStrictEqual(reply);
  return client.getQueryCache().find<Reply>({ queryKey: queryKeys.briefings });
};

const paces = (
  steps: readonly Step[],
  client: Client = createAppQueryClient(),
): Promise<readonly ReturnType<typeof pacedRefetchMs>[]> =>
  steps.reduce<Promise<readonly ReturnType<typeof pacedRefetchMs>[]>>(
    async (prior, step) => {
      const earlier = await prior;
      const query = await answer(client, step.reply);
      if (query === undefined) return expect.unreachable();
      const pace = pacedRefetchMs(query, step.base);
      expect(pacedRefetchMs(query, step.base)).toBe(pace);
      return [...earlier, pace];
    },
    Promise.resolve([]),
  );

const repeat = (base: Base, times: 1 | 3 | 5 | 7): readonly Step[] =>
  Array.from({ length: times }, () => ({ reply: failed, base }));

test("pacedRefetchMs doubles from each base on new unfinished replies, caps at 60 seconds, and does not grow on repeated reads of one reply", async () => {
  expect(await paces(repeat(2000, 7))).toStrictEqual([
    2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000,
  ]);
  expect(await paces(repeat(5000, 5))).toStrictEqual([
    5000, 10_000, 20_000, 40_000, 60_000,
  ]);
  expect(await paces(repeat(10_000, 5))).toStrictEqual([
    10_000, 20_000, 40_000, 60_000, 60_000,
  ]);
  expect(await paces(repeat(15_000, 5))).toStrictEqual([
    15_000, 30_000, 60_000, 60_000, 60_000,
  ]);
});

test("pacedRefetchMs keeps counting when the base changes while replies stay unfinished, jumping to a larger base", async () => {
  expect(
    await paces([
      { reply: failed, base: 2000 },
      { reply: settled, base: 2000 },
      { reply: failed, base: 2000 },
      { reply: settled, base: 10_000 },
      { reply: settled, base: 10_000 },
      { reply: settled, base: 5000 },
      { reply: failed, base: 2000 },
    ]),
  ).toStrictEqual([2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000]);
  expect(
    await paces([
      { reply: settled, base: 2000 },
      { reply: settled, base: 15_000 },
      { reply: settled, base: 15_000 },
    ]),
  ).toStrictEqual([2000, 15_000, 30_000]);
});

test("pacedRefetchMs forgets the streak once a reply settles and starts again from the base", async () => {
  expect(
    await paces([
      ...repeat(2000, 3),
      { reply: settled, base: 0 },
      ...repeat(2000, 1),
      { reply: settled, base: 0 },
      ...repeat(15_000, 1),
    ]),
  ).toStrictEqual([2000, 4000, 8000, 0, 2000, 0, 15_000]);
});

test("pacedRefetchMs keeps a separate pace for each query", async () => {
  const client = createAppQueryClient();
  expect(await paces(repeat(2000, 3), client)).toStrictEqual([
    2000, 4000, 8000,
  ]);
  expect(await paces(repeat(2000, 1))).toStrictEqual([2000]);
  expect(await paces(repeat(2000, 1), client)).toStrictEqual([16_000]);
});

test("retryPacedRefetchMs backs off only retryable failures and stops on success or permanent failure", async () => {
  const client = createAppQueryClient();
  const retried = await [
    failed,
    failed,
    failed,
    settled,
    failed,
    broken,
  ].reduce<Promise<readonly ReturnType<typeof pacedRefetchMs>[]>>(
    async (prior, reply) => {
      const earlier = await prior;
      const query = await answer(client, reply);
      if (query === undefined) return expect.unreachable();
      return [...earlier, retryPacedRefetchMs(query)];
    },
    Promise.resolve([]),
  );
  expect(retried).toStrictEqual([2000, 4000, 8000, 0, 2000, 0]);
});

test("a retry request forgets the backoff so the next failure waits only the base interval, even if the pace is read again before the reply arrives", async () => {
  const client = createAppQueryClient();
  expect(await paces(repeat(2000, 3), client)).toStrictEqual([
    2000, 4000, 8000,
  ]);
  detach({ kind: "retry-queries", client, keys: [queryKeys.briefings] });
  const waiting = client
    .getQueryCache()
    .find<Reply>({ queryKey: queryKeys.briefings });
  if (waiting === undefined) return expect.unreachable();
  expect(pacedRefetchMs(waiting, 2000)).toBe(2000);
  expect(await paces(repeat(2000, 3), client)).toStrictEqual([
    2000, 4000, 8000,
  ]);
  detach({ kind: "invalidate-queries", client, keys: [queryKeys.briefings] });
  expect(await paces(repeat(2000, 1), client)).toStrictEqual([16_000]);
});

const escalated = (
  client: Client,
  queryKey: typeof queryKeys.portfolio,
): readonly ReturnType<typeof pacedRefetchMs>[] =>
  Array.from({ length: 3 }, () => {
    expect(client.setQueryData<Reply>(queryKey, failed)).toStrictEqual(failed);
    const query = client.getQueryCache().find<Reply>({ queryKey });
    return query === undefined
      ? expect.unreachable()
      : pacedRefetchMs(query, 2000);
  });

test("a retry request leaves the backoff of queries outside its keys untouched", async () => {
  const client = createAppQueryClient();
  expect(await paces(repeat(2000, 3), client)).toStrictEqual([
    2000, 4000, 8000,
  ]);
  expect(escalated(client, queryKeys.portfolio)).toStrictEqual([
    2000, 4000, 8000,
  ]);
  detach({ kind: "retry-queries", client, keys: [queryKeys.briefings] });
  expect(await paces(repeat(2000, 1), client)).toStrictEqual([2000]);
  expect(client.setQueryData<Reply>(queryKeys.portfolio, failed)).toStrictEqual(
    failed,
  );
  const other = client
    .getQueryCache()
    .find<Reply>({ queryKey: queryKeys.portfolio });
  if (other === undefined) return expect.unreachable();
  expect(pacedRefetchMs(other, 2000)).toBe(16_000);
});
