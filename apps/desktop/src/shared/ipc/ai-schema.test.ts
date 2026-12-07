import { expect, test } from "vitest";
import { aiModels, aiSettingsSchema } from "./ai-schema";

test("aiSettingsSchema accepts all three Gemini models across all six tasks", () => {
  expect(aiModels).toStrictEqual([
    "opus",
    "sonnet",
    "haiku",
    "gpt-sol",
    "gpt-luna",
    "gemini-neon",
    "gemini-carbon",
    "gemini-hydrogen",
  ]);
  const parsed = aiSettingsSchema.safeParse({
    tasks: [
      { task: "chat", model: "gemini-neon", effort: "medium" },
      { task: "estimate", model: "gemini-carbon", effort: "high" },
      { task: "deep-research", model: "gemini-hydrogen", effort: "xhigh" },
      { task: "briefing", model: "gemini-carbon", effort: "medium" },
      { task: "news-summary", model: "gemini-hydrogen", effort: "low" },
      { task: "collection", model: "gemini-neon", effort: "low" },
    ],
    budget_percent: "70",
    usage_percent: null,
    claude_config_dir: null,
  });
  expect(parsed.success).toBe(true);
});
