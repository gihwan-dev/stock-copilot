import { z } from "zod";
import {
  freeTextSchema,
  parseFreeText,
  type FreeText,
  type Result,
  type Timestamp,
} from "../lib";
import { commands } from "./bindings";
import { settleCall } from "./call";
import { statusIpcText } from "./messages";
import {
  settleWithSchema,
  wireOutcome,
  type IpcFailure,
  type WireOutcome,
} from "./schema";
import { wireTimestamp } from "./wire-values";

export type MarketLinkState =
  | "stream-connected"
  | "stream-reconnecting"
  | "polling"
  | "market-closed"
  | "disconnected";

type MarketOpenState = "open" | "closed";

type TelemetryTaskKind =
  | "holdings-sync"
  | "transactions-sync"
  | "briefing"
  | "research"
  | "estimate"
  | "backfill"
  | "scoring"
  | "backup"
  | "other-job";

export type TelemetryTask = {
  readonly kind: TelemetryTaskKind;
  readonly detail?: FreeText | undefined;
};

export type TelemetryChannelId =
  | "toss-quote"
  | "account-sync"
  | "exchange-rate"
  | "disclosures-news"
  | "fundamentals-macro"
  | "ai-jobs";

type TelemetryTransport = "socket" | "polling" | "scheduled" | "on-demand";

export type TelemetryHealth = "live" | "active" | "idle" | "closed" | "error";

export type TelemetryChannel = {
  readonly id: TelemetryChannelId;
  readonly transport: TelemetryTransport;
  readonly health: TelemetryHealth;
  readonly lastReceivedAt?: Timestamp | undefined;
  readonly nextCheckAt?: Timestamp | undefined;
};

export type LiveTelemetryView = {
  readonly serverNow: Timestamp;
  readonly marketLink: MarketLinkState;
  readonly krMarket: MarketOpenState;
  readonly usMarket: MarketOpenState;
  readonly lastCheckedAt?: Timestamp | undefined;
  readonly activeTasks: readonly TelemetryTask[];
  readonly channels: readonly TelemetryChannel[];
};

const taskSchema = z
  .strictObject({
    kind: z.enum([
      "holdings-sync",
      "transactions-sync",
      "briefing",
      "research",
      "estimate",
      "backfill",
      "scoring",
      "backup",
      "other-job",
    ]),
    detail: freeTextSchema.nullish(),
  })
  .transform((raw): TelemetryTask => ({
    kind: raw.kind,
    ...(raw.detail === undefined || raw.detail === null
      ? {}
      : { detail: raw.detail }),
  }));

const channelSchema = z
  .strictObject({
    id: z.enum([
      "toss-quote",
      "account-sync",
      "exchange-rate",
      "disclosures-news",
      "fundamentals-macro",
      "ai-jobs",
    ]),
    transport: z.enum(["socket", "polling", "scheduled", "on-demand"]),
    health: z.enum(["live", "active", "idle", "closed", "error"]),
    last_received_at: wireTimestamp.nullish(),
    next_check_at: wireTimestamp.nullish(),
  })
  .transform((raw): TelemetryChannel => ({
    id: raw.id,
    transport: raw.transport,
    health: raw.health,
    ...(raw.last_received_at === undefined || raw.last_received_at === null
      ? {}
      : { lastReceivedAt: raw.last_received_at }),
    ...(raw.next_check_at === undefined || raw.next_check_at === null
      ? {}
      : { nextCheckAt: raw.next_check_at }),
  }));

const telemetrySchema = z
  .strictObject({
    server_now: wireTimestamp,
    market_link: z.enum([
      "stream-connected",
      "stream-reconnecting",
      "polling",
      "market-closed",
      "disconnected",
    ]),
    kr_market: z.enum(["open", "closed"]),
    us_market: z.enum(["open", "closed"]),
    last_checked_at: wireTimestamp.nullish(),
    active_tasks: z.array(taskSchema),
    channels: z.array(channelSchema),
  })
  .transform((raw): LiveTelemetryView => ({
    serverNow: raw.server_now,
    marketLink: raw.market_link,
    krMarket: raw.kr_market,
    usMarket: raw.us_market,
    ...(raw.last_checked_at === undefined || raw.last_checked_at === null
      ? {}
      : { lastCheckedAt: raw.last_checked_at }),
    activeTasks: raw.active_tasks,
    channels: raw.channels,
  }));

const envelopeSchema = z
  .strictObject({
    jobs: z.array(z.unknown()),
    checked_at: wireTimestamp.nullish(),
    telemetry: telemetrySchema,
  })
  .transform((raw): LiveTelemetryView => raw.telemetry);

const settleLiveTelemetry = (
  outcome: WireOutcome,
): Result<LiveTelemetryView, IpcFailure> =>
  settleWithSchema(outcome, envelopeSchema);

export const getLiveTelemetry = (): Promise<
  Result<LiveTelemetryView, IpcFailure>
> =>
  settleCall(commands.getDataStatus({ scope: "telemetry" }), (outcome) =>
    settleLiveTelemetry(wireOutcome(outcome)),
  );

type TaskActivity = "running" | "idle";

type TelemetryReply = Result<LiveTelemetryView, IpcFailure> | undefined;

const briefingTaskActivity =
  (
    detailKey: "task.weekly-review" | "task.journal-review",
  ): ((telemetry: TelemetryReply) => TaskActivity) =>
  (telemetry: TelemetryReply): TaskActivity => {
    const detail = parseFreeText(statusIpcText(detailKey, "ko"));
    if (telemetry?.kind !== "ok" || detail.kind !== "ok") {
      return "idle";
    }
    return telemetry.value.activeTasks.some(
      (task) => task.kind === "briefing" && task.detail === detail.value,
    )
      ? "running"
      : "idle";
  };

export const weeklyReviewActivity = briefingTaskActivity("task.weekly-review");

export const journalReviewActivity = briefingTaskActivity(
  "task.journal-review",
);
