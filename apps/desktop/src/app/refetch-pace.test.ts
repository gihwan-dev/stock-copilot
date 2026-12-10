import { expect, test } from "vitest";
import { err, ok, type Result } from "../shared/lib";
import type { IpcFailure } from "../shared/ipc";
import { pacedRefetchMs, type PacedRefetchMs } from "../shared/platform";
import { createAppQueryClient } from "./query";

type Reply = Result<"ready", IpcFailure>;

const failed: Reply = err({ kind: "timeout" });
const settled: Reply = ok("ready");

const paceKey = ["refetch-pace"] as const;

const fetched = async (
  client: ReturnType<typeof createAppQueryClient>,
  reply: Reply,
): Promise<Parameters<typeof pacedRefetchMs>[0] | undefined> => {
  const data = await client.query({
    queryKey: paceKey,
    queryFn: (): Promise<Reply> => Promise.resolve(reply),
    staleTime: 0,
  });
  expect(data).toStrictEqual(reply);
  return client.getQueryCache().find({ queryKey: paceKey });
};

test("pacedRefetchMs doubles the interval on each new consecutive failure, caps at 60 seconds, and does not grow on repeated reads of one result", async () => {
  const client = createAppQueryClient();
  const seen = await Array.from({ length: 7 }).reduce<
    Promise<readonly PacedRefetchMs[]>
  >(async (prior) => {
    const earlier = await prior;
    const query = await fetched(client, failed);
    expect(query).toBeDefined();
    if (query === undefined) return earlier;
    const pace = pacedRefetchMs(query, 2000, "failure");
    expect(pacedRefetchMs(query, 2000, "failure")).toBe(pace);
    return [...earlier, pace];
  }, Promise.resolve([]));
  expect(seen).toStrictEqual([
    2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000,
  ]);
});

test("pacedRefetchMs returns to the base interval after a success or when the polling reason changes", async () => {
  const client = createAppQueryClient();
  const first = await fetched(client, failed);
  expect(first).toBeDefined();
  if (first === undefined) return;
  expect(pacedRefetchMs(first, 15_000, "failure")).toBe(15_000);
  const second = await fetched(client, failed);
  expect(second).toBeDefined();
  if (second === undefined) return;
  expect(pacedRefetchMs(second, 15_000, "failure")).toBe(30_000);

  const pending = await fetched(client, settled);
  expect(pending).toBeDefined();
  if (pending === undefined) return;
  expect(pacedRefetchMs(pending, 15_000, "pending")).toBe(15_000);

  const done = await fetched(client, settled);
  expect(done).toBeDefined();
  if (done === undefined) return;
  expect(pacedRefetchMs(done, 0, "pending")).toBe(0);

  const again = await fetched(client, failed);
  expect(again).toBeDefined();
  if (again === undefined) return;
  expect(pacedRefetchMs(again, 2000, "failure")).toBe(2000);
  expect(pacedRefetchMs(again, 5000, "pending")).toBe(5000);
});

test("pacedRefetchMs keeps a separate pace for each query", async () => {
  const client = createAppQueryClient();
  const first = await fetched(client, failed);
  expect(first).toBeDefined();
  if (first === undefined) return;
  expect(pacedRefetchMs(first, 2000, "failure")).toBe(2000);
  const second = await fetched(client, failed);
  expect(second).toBe(first);
  if (second === undefined) return;
  expect(pacedRefetchMs(second, 2000, "failure")).toBe(4000);
  const fresh = await fetched(createAppQueryClient(), failed);
  expect(fresh).toBeDefined();
  expect(fresh).not.toBe(first);
  if (fresh === undefined) return;
  expect(pacedRefetchMs(fresh, 2000, "failure")).toBe(2000);
});
