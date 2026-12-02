import { expect, test } from "vitest";
import type {
  AiSettings,
  AiTaskSetting,
  IpcFailure,
} from "../../../shared/ipc";
import { err, ok } from "../../../shared/lib";
import { aiNotice, storedModelNotice, type AiChange } from "./notice";

const denied: IpcFailure = {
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
const budget: AiChange = { kind: "budget", percent: "80" };
const config: AiChange = { kind: "config", path: null };
const plain: AiSettings = {
  tasks: [{ task: "chat", model: "opus", effort: "medium" }],
  budget_percent: "70",
  usage_percent: null,
  claude_config_dir: null,
};
const refused: AiSettings = { ...plain, model_notice: "refused" };
const moved: AiSettings = { ...plain, model_notice: "moved" };

test("a refused model choice comes back as an unchanged reply with a note", () => {
  expect(aiNotice("saved", task, ok(refused))).toBe("model-refused");
  expect(aiNotice("saved", task, ok(plain))).toBe("saved");
  expect(aiNotice("saved", task, ok(moved))).toBe("saved");
});

test("a storage permission failure is not shown as a model refusal", () => {
  expect(aiNotice("failed", task, err(denied))).toBe("save-blocked");
  expect(aiNotice("failed", budget, err(denied))).toBe("save-blocked");
  expect(aiNotice("failed", config, err(denied))).toBe("failed");
  expect(aiNotice("failed", task, err(busy))).toBe("failed");
  expect(aiNotice("failed", task, err({ kind: "timeout" }))).toBe("failed");
});

test("nothing is shown before a reply arrives", () => {
  expect(aiNotice("pending", task, ok(refused))).toBe("pending");
  expect(aiNotice("pending", task, undefined)).toBe("pending");
  expect(aiNotice("idle", undefined, undefined)).toBe("idle");
});

test("only a moved stored choice raises the stored-model notice", () => {
  expect(storedModelNotice(moved)).toBe("moved");
  expect(storedModelNotice(plain)).toBe("none");
  expect(storedModelNotice(refused)).toBe("none");
});
