import { expect, test } from "vitest";
import { settledChoice } from "./assistant-state";

test("the chat route opens the panel and the panel stays after leaving the route", () => {
  const entered = settledChoice(undefined, "chat-route");
  expect(entered).toBe("open");
  expect(settledChoice(entered, "elsewhere")).toBe("open");
});

test("no panel exists before the user or the chat route asks for one", () => {
  expect(settledChoice(undefined, "elsewhere")).toBeUndefined();
});

test("a panel the user folded on the chat route stays folded", () => {
  expect(settledChoice("closed", "chat-route")).toBe("closed");
  expect(settledChoice("closed", "elsewhere")).toBe("closed");
});
