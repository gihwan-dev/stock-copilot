import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { journalClient } from "./journal-calls";
import {
  settleJournalFolder,
  settleJournalFolderOpened,
} from "./journal-schema";
import { getLiveTelemetry, journalReviewActivity } from "./live-telemetry";
import { statusIpcText } from "./messages";
import { settleSchedules } from "./schedule-call";
import { wire } from "./schema";
import { installCommandWindow, resetCommands } from "./testing/fakes";
import { mockCommands } from "./testing/mockBindings";
import { responses } from "./testing/responses";

beforeEach(installCommandWindow);
afterEach(resetCommands);

test("the copy folder path is read as recorded and an empty path is refused", () => {
  expect(
    settleJournalFolder({
      status: "ok",
      data: wire(responses.getJournalFolder),
    }),
  ).toStrictEqual({
    kind: "ok",
    value: { path: responses.getJournalFolder.path },
  });
  expect(
    [{ path: "" }, { path: "/tmp/journal", extra: "x" }, {}].map((data) =>
      settleJournalFolder({ status: "ok", data: wire(data) }),
    ),
  ).toStrictEqual([
    { kind: "err", error: { kind: "invalid-response" } },
    { kind: "err", error: { kind: "invalid-response" } },
    { kind: "err", error: { kind: "invalid-response" } },
  ]);
  expect(
    settleJournalFolderOpened({
      status: "ok",
      data: wire({ status: "closed" }),
    }),
  ).toStrictEqual({ kind: "err", error: { kind: "invalid-response" } });
});

test("the client asks for the copy folder and opens it with the fixed scope", async () => {
  const folder = vi.fn(() => responses.getJournalFolder);
  const open = vi.fn(() => responses.openJournalFolder);
  mockCommands({ getJournalFolder: folder, openJournalFolder: open });
  expect(await journalClient.folder()).toStrictEqual({
    kind: "ok",
    value: { path: responses.getJournalFolder.path },
  });
  expect(await journalClient.openFolder()).toStrictEqual({
    kind: "ok",
    value: { status: "opened" },
  });
  expect(folder.mock.calls).toStrictEqual([[{ request: { scope: "copies" } }]]);
  expect(open.mock.calls).toStrictEqual([[{ request: { scope: "copies" } }]]);
});

test("the daily journal review appears in the schedule editor under its own name", () => {
  const [first] = responses.getJobSchedules.jobs;
  const result = settleSchedules({
    status: "ok",
    data: wire({
      jobs: [
        {
          ...first,
          job: "journal-review",
          enabled: "on",
          time: { hour: 22, minute: 0 },
        },
      ],
    }),
  });
  expect(result).toStrictEqual({
    kind: "ok",
    value: { jobs: [{ job: "journal-review", state: "on", time: "22:00" }] },
  });
});

const idleTelemetry = {
  jobs: [],
  checked_at: "2026-12-12T22:00:10+09:00",
  telemetry: {
    server_now: "2026-12-12T22:00:10+09:00",
    market_link: "stream-connected",
    kr_market: "closed",
    us_market: "closed",
    last_checked_at: "2026-12-12T22:00:00+09:00",
    active_tasks: [],
    channels: [
      { id: "toss-quote", transport: "socket", health: "idle" },
      { id: "account-sync", transport: "scheduled", health: "idle" },
      { id: "exchange-rate", transport: "polling", health: "idle" },
      { id: "disclosures-news", transport: "polling", health: "idle" },
      { id: "fundamentals-macro", transport: "on-demand", health: "idle" },
      { id: "ai-jobs", transport: "scheduled", health: "active" },
    ],
  },
} as const;

test("the journal review counts as running only while its own task is active", async () => {
  const journalTask = {
    kind: "briefing",
    detail: statusIpcText("task.journal-review", "ko"),
  } as const;
  const weeklyTask = {
    kind: "briefing",
    detail: statusIpcText("task.weekly-review", "ko"),
  } as const;
  mockCommands({
    getDataStatus: () => ({
      jobs: [],
      checked_at: idleTelemetry.checked_at,
      telemetry: {
        ...idleTelemetry.telemetry,
        active_tasks: [journalTask],
        channels: [...idleTelemetry.telemetry.channels],
      },
    }),
  });
  expect(journalReviewActivity(await getLiveTelemetry())).toBe("running");
  mockCommands({
    getDataStatus: () => ({
      jobs: [],
      checked_at: idleTelemetry.checked_at,
      telemetry: {
        ...idleTelemetry.telemetry,
        active_tasks: [weeklyTask],
        channels: [...idleTelemetry.telemetry.channels],
      },
    }),
  });
  expect(journalReviewActivity(await getLiveTelemetry())).toBe("idle");
  expect(journalReviewActivity(undefined)).toBe("idle");
});
