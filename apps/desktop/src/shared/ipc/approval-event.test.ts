import { expect, test } from "vitest";
import { parseApprovalRequest } from "./event-schema";

test("an AI approval request names the proposal it points at", () => {
  expect(parseApprovalRequest({ AiApprovalRequested: "proposal-1" })).toBe(
    "proposal-1",
  );
});

test("other events and malformed requests point at nothing", () => {
  expect(parseApprovalRequest("SettingsChanged")).toBeUndefined();
  expect(parseApprovalRequest({ PriceMoved: "005930" })).toBeUndefined();
  expect(parseApprovalRequest({ AiApprovalRequested: "" })).toBeUndefined();
  expect(parseApprovalRequest({ AiApprovalRequested: 7 })).toBeUndefined();
  expect(
    parseApprovalRequest({ AiApprovalRequested: "p-1", extra: "x" }),
  ).toBeUndefined();
});
