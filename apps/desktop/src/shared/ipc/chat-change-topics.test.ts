import { expect, test } from "vitest";
import { parseChatStreamEvent } from "./chat-schema";
import { chatChangeTopics, type ChatToolTopic } from "./chat-types";
import { wire } from "./schema";

type ToolSample =
  "get_thesis" | "update_thesis" | "get_estimate_task" | "submit_estimate";

const parsedTopic = (tool: ToolSample): ChatToolTopic | undefined => {
  const parsed = parseChatStreamEvent(
    wire({
      sequence: 1,
      turn_id: "turn-1",
      chunk: { ToolCallStarted: { server: "stock-copilot", tool } },
    }),
  );
  return parsed.kind === "ok" &&
    parsed.value.chunk.kind === "content" &&
    parsed.value.chunk.content.kind === "tool-started"
    ? parsed.value.chunk.content.topic
    : undefined;
};

const changeMembership = (
  topic: ChatToolTopic | undefined,
): "change" | "read-only" =>
  chatChangeTopics.some((known) => known === topic) ? "change" : "read-only";

test("state-changing thesis and estimate tools map to separate change topics", () => {
  const updateThesis = parsedTopic("update_thesis");
  const submitEstimate = parsedTopic("submit_estimate");
  expect(updateThesis).toBe("update-thesis");
  expect(submitEstimate).toBe("submit-estimate");
  expect(changeMembership(updateThesis)).toBe("change");
  expect(changeMembership(submitEstimate)).toBe("change");
});

test("read-only thesis and estimate tools stay outside change topics", () => {
  const getThesis = parsedTopic("get_thesis");
  const getEstimateTask = parsedTopic("get_estimate_task");
  expect(getThesis).toBe("thesis");
  expect(getEstimateTask).toBe("estimate");
  expect(changeMembership(getThesis)).toBe("read-only");
  expect(changeMembership(getEstimateTask)).toBe("read-only");
});
