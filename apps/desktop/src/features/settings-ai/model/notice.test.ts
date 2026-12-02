import { expect, test } from "vitest";
import type { AiTaskSetting, IpcFailure } from "../../../shared/ipc";
import { err } from "../../../shared/lib";
import { aiNotice, type AiChange } from "./notice";

const refused: IpcFailure = {
  kind: "command",
  error: { kind: "user-fixable" },
};
const busy: IpcFailure = { kind: "command", error: { kind: "retryable" } };
const setting: AiTaskSetting = {
  task: "chat",
  model: "gemini-neon",
  effort: "medium",
};
const task: AiChange = { kind: "task", setting };
const config: AiChange = { kind: "config", path: null };

test("a refused model choice is told apart from other save failures", () => {
  expect(aiNotice("failed", task, err(refused))).toBe("model-refused");
  expect(aiNotice("failed", task, err(busy))).toBe("failed");
  expect(aiNotice("failed", task, err({ kind: "timeout" }))).toBe("failed");
  expect(aiNotice("failed", config, err(refused))).toBe("failed");
});

test("the refusal shows only once the save has failed", () => {
  expect(aiNotice("pending", task, err(refused))).toBe("pending");
  expect(aiNotice("saved", task, undefined)).toBe("saved");
  expect(aiNotice("idle", undefined, undefined)).toBe("idle");
});
