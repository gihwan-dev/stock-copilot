import { z } from "zod";
import { chatIdSchema, type Result } from "../lib";
import {
  failures,
  failuresCodes,
  turnStatuses,
  turnStatusesCodes,
} from "./chat-codes";
import type {
  ChatFailureReason,
  ChatTurnSettled,
  ChatTurnStatus,
} from "./chat-types";
import { settleWithSchema, type IpcFailure, type WireOutcome } from "./schema";

export const failureSchema = z
  .enum(failuresCodes)
  .transform((key): ChatFailureReason => failures[key]);

export const turnStatusSchema = z
  .enum(turnStatusesCodes)
  .transform((key): ChatTurnStatus => turnStatuses[key]);

export const failureField = { failure_reason: failureSchema.nullish() };

export const withFailure = (
  status: ChatTurnStatus | null | undefined,
  failure: ChatFailureReason | null | undefined,
): { readonly failure?: ChatFailureReason } =>
  status === "failed" && failure !== null && failure !== undefined
    ? { failure }
    : {};

const turnSchema = z
  .object({ turn_id: chatIdSchema, status: turnStatusSchema, ...failureField })
  .transform((value): ChatTurnSettled => ({
    status: value.status,
    ...withFailure(value.status, value.failure_reason),
  }));

export const settleChatTurn = (
  outcome: WireOutcome,
): Result<ChatTurnSettled, IpcFailure> => settleWithSchema(outcome, turnSchema);
