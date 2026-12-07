import { expect, test, vi } from "vitest";
import { Select } from "../../../shared/ds";
import {
  aiModels,
  type AiModel,
  type AiSettings,
  type AiTaskSetting,
} from "../../../shared/ipc";
import { aiText } from "../messages";
import type { AiChange } from "../model";
import { applyModelChoice, inputOf, modelChoices, pickModel } from "./choices";
import { ModelsCard } from "./ModelsCard";

const allTasks: readonly AiTaskSetting[] = [
  { task: "chat", model: "opus", effort: "medium" },
  { task: "estimate", model: "opus", effort: "high" },
  { task: "deep-research", model: "opus", effort: "high" },
  { task: "briefing", model: "sonnet", effort: "medium" },
  { task: "news-summary", model: "haiku", effort: "low" },
  { task: "collection", model: "haiku", effort: "low" },
];

const settings: AiSettings = {
  tasks: allTasks,
  budget_percent: "70",
  usage_percent: null,
  claude_config_dir: null,
};

const geminiModels: readonly AiModel[] = [
  "gemini-neon",
  "gemini-carbon",
  "gemini-hydrogen",
];

test("model choices list all eight models with concise Gemini labels", () => {
  expect(aiModels).toHaveLength(8);
  expect(modelChoices).toHaveLength(8);
  expect(
    modelChoices.map((option) => ({
      value: option.value,
      label: option.label,
    })),
  ).toStrictEqual([
    { value: "opus", label: aiText("ai.model.opus", "ko") },
    { value: "sonnet", label: aiText("ai.model.sonnet", "ko") },
    { value: "haiku", label: aiText("ai.model.haiku", "ko") },
    { value: "gpt-sol", label: aiText("ai.model.gpt-sol", "ko") },
    { value: "gpt-luna", label: aiText("ai.model.gpt-luna", "ko") },
    { value: "gemini-neon", label: aiText("ai.model.gemini-neon", "ko") },
    { value: "gemini-carbon", label: aiText("ai.model.gemini-carbon", "ko") },
    {
      value: "gemini-hydrogen",
      label: aiText("ai.model.gemini-hydrogen", "ko"),
    },
  ]);
  expect(aiText("ai.model.gemini-neon", "ko")).toBe("Gemini Neon");
  expect(aiText("ai.model.gemini-carbon", "ko")).toBe("Gemini Carbon");
  expect(aiText("ai.model.gemini-hydrogen", "ko")).toBe("Gemini Hydrogen");
  expect(
    modelChoices.every((option) => !option.label.includes("Antigravity")),
  ).toBe(true);
});

test("every task row offers all eight models and saves all three Gemini choices", () => {
  const save = vi.fn<(change: AiChange) => void>();
  const card = ModelsCard({ settings, save });
  expect(card.props).toHaveProperty("children.props.children.1.length", 6);
  allTasks.forEach((row, index) => {
    const selectPath = `children.props.children.1.${String(index)}.props.children.1.props.children.0`;
    expect(card.props).toHaveProperty(`${selectPath}.type`, Select);
    expect(card.props).toHaveProperty(
      `${selectPath}.props.label`,
      aiText("ai.modelHeader", "ko"),
    );
    expect(card.props).toHaveProperty(
      `${selectPath}.props.options`,
      modelChoices,
    );
    geminiModels.forEach((model) => {
      const value = inputOf(model);
      expect.assert(value !== undefined);
      expect(pickModel(value)).toBe(model);
      applyModelChoice(row, value, save);
      expect(save).toHaveBeenCalledWith({
        kind: "task",
        setting: { ...row, model },
      });
    });
  });
  expect(save).toHaveBeenCalledTimes(18);
});
