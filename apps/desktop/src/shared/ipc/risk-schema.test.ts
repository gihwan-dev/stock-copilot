import { expect, test } from "vitest";
import { text } from "../lib";
import { defaultOrderSettings, defaultProfile } from "./risk-editor";
import {
  orderRequest,
  profileRequest,
  settleRiskSave,
  settleRiskSettings,
} from "./risk-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

test("settleRiskSettings turns the recorded defaults into the editor drafts", () => {
  const result = settleRiskSettings({
    status: "ok",
    data: wire(responses.getRiskSettings),
  });
  expect(result).toStrictEqual({
    kind: "ok",
    value: {
      profile: { ...defaultProfile, excludedSectors: [], availableSectors: [] },
      order: defaultOrderSettings,
    },
  });
});

test("settleRiskSettings rejects unknown values and classifies command errors", () => {
  expect(
    settleRiskSettings({
      status: "ok",
      data: wire({
        ...responses.getRiskSettings,
        order: { ...responses.getRiskSettings.order, card_expiry: "60" },
      }),
    }).kind,
  ).toBe("err");
  expect(
    settleRiskSettings({ status: "error", error: wire({ kind: "no-data" }) }),
  ).toStrictEqual({
    kind: "err",
    error: { kind: "command", error: { kind: "no-data" } },
  });
});

test("settleRiskSave keeps declined and explains a rejection in one sentence", () => {
  expect(
    settleRiskSave({ status: "ok", data: wire(responses.saveInvestorProfile) }),
  ).toStrictEqual({ kind: "ok", value: { kind: "declined" } });
  const rejected = settleRiskSave({
    status: "ok",
    data: wire({ kind: "rejected", rejection: "unsupported-exclusion" }),
  });
  expect(rejected.kind).toBe("ok");
  if (rejected.kind === "ok" && rejected.value.kind === "rejected") {
    expect(rejected.value.reason).toBe(
      text("risk.rejectUnsupportedExclusion", "ko"),
    );
  }
});

test("draft requests use the snake case wire names", () => {
  expect(profileRequest(defaultProfile)).toStrictEqual({
    horizon: "weeks-to-months",
    risk_appetite: "neutral",
    instrument_cap: "20",
    sector_cap: "40",
    excluded_types: [],
  });
  expect(orderRequest(defaultOrderSettings)).toStrictEqual({
    market_orders: "off",
    hours_horizon: "off",
    card_expiry: "10",
    order_count_limit: "off",
  });
});

test("a saved sector outside the catalog is preserved and can be cleared", () => {
  const view = settleRiskSettings({
    status: "ok",
    data: wire({
      ...responses.getRiskSettings,
      profile: {
        ...responses.getRiskSettings.profile,
        excluded_sectors: ["old"],
      },
      available_sectors: [
        { id: "old", name: "" },
        { id: "chip", name: "Semiconductors" },
      ],
    }),
  });
  expect(view.kind).toBe("ok");
  if (view.kind !== "ok") return;
  expect(view.value.profile.availableSectors).toStrictEqual([
    { id: "old", name: null },
    { id: "chip", name: "Semiconductors" },
  ]);
  expect(profileRequest(view.value.profile).excluded_sectors).toStrictEqual([
    "old",
  ]);
  expect(
    profileRequest({ ...view.value.profile, excludedSectors: [] })
      .excluded_sectors,
  ).toStrictEqual([]);
});
