import { expect, test } from "vitest";
import { parseFreeText, type FreeText } from "./brand";
import { contextTools } from "./context-scope";
import { text } from "./messages";

const words = (raw = ""): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

test("composeContextPath joins hierarchy segments with deduplication and fallback", () => {
  expect(
    contextTools.composePath([
      words("My Status"),
      words("Holdings"),
      words("Holdings"),
      words("  Alpha Semi \n "),
    ]),
  ).toBe("My Status › Holdings › Alpha Semi");
  expect(contextTools.composePath([words("   "), words("\n\t")])).toBe(
    text("quote.originScreen", "ko"),
  );
});

test("normalizeContextBody collapses extra whitespace and blank lines while preserving line breaks", () => {
  expect(
    contextTools.normalizeBody(
      words("  Alpha   005930 \r\n\r\n   10sh | 720,000 KRW  \n  "),
    ),
  ).toBe("Alpha 005930\n10sh | 720,000 KRW");
  expect(contextTools.normalizeBody(words(" \n\t "))).toBeUndefined();
});

test("buildContextQuote produces a Quote from nested labels and body text", () => {
  expect(
    contextTools.buildQuote(
      [words("Dashboard"), words("Holdings Review"), words("Alpha")],
      words("  Key summary\n  Weight 12%  "),
    ),
  ).toStrictEqual({
    source: "Dashboard › Holdings Review › Alpha",
    text: "Key summary\nWeight 12%",
  });
  expect(
    contextTools.buildQuote([words("Dashboard")], words("   \n  ")),
  ).toBeUndefined();
});

test("contextSnippet flattens multiline text and clips long previews", () => {
  expect(contextTools.snippet(words("line one\nline two"))).toBe(
    "line one line two",
  );
  const clipped = contextTools.snippet(words("a".repeat(90)));
  expect(clipped).toBeDefined();
  expect(Array.from(clipped ?? "")).toHaveLength(64);
  expect(clipped?.endsWith("…")).toBe(true);
});

test("isPickerKey matches both Latin c/C and Korean IME KeyC", () => {
  expect(contextTools.isPickerKey(words("c"), words("KeyC"))).toBe("yes");
  expect(contextTools.isPickerKey(words("C"), words("KeyC"))).toBe("yes");
  expect(
    contextTools.isPickerKey(
      words(String.fromCodePoint(0x314a)),
      words("KeyC"),
    ),
  ).toBe("yes");
  expect(contextTools.isPickerKey(words("Process"), words("KeyC"))).toBe("yes");
  expect(contextTools.isPickerKey(words("c"), words(""))).toBe("yes");
  expect(contextTools.isPickerKey(words("v"), words("KeyV"))).toBe("no");
  expect(
    contextTools.isPickerKey(
      words(String.fromCodePoint(0x314d)),
      words("KeyV"),
    ),
  ).toBe("no");
});
