import { expect, test } from "vitest";
import { parseFreeText, type FreeText } from "./brand";
import { addQuote, makeQuote } from "./quote";

const words = (raw = ""): FreeText => {
  const parsed = parseFreeText(raw);
  return parsed.kind === "ok" ? parsed.value : expect.unreachable();
};

test("a quote keeps its text and gets a one-line source label", () => {
  expect(
    makeQuote(
      words("  My status\n>\u2028Holdings\t"),
      words("\n005930 Alpha\n000660 Beta  "),
    ),
  ).toStrictEqual({
    source: "My status > Holdings",
    text: "005930 Alpha\n000660 Beta",
  });
});

test("blank text or a blank source makes no quote", () => {
  expect(makeQuote(words("screen"), words(" \n\t "))).toBeUndefined();
  expect(makeQuote(words(" \n "), words("body"))).toBeUndefined();
});

test("text and source are cut at the limits the core accepts, counting characters not code units", () => {
  const long = makeQuote(words("a".repeat(200)), words("😀".repeat(2500)));
  expect(long).toBeDefined();
  expect(Array.from(long?.text ?? "")).toHaveLength(2000);
  expect(long?.text.endsWith("😀…")).toBe(true);
  expect(Array.from(long?.source ?? "")).toHaveLength(80);
  const exact = makeQuote(words("screen"), words("a".repeat(2000)));
  expect(exact?.text).toBe("a".repeat(2000));
});

test("the list holds at most five quotes and drops an exact repeat", () => {
  const quote = (index: 0 | 1 | 2 | 3 | 4 | 5): ReturnType<typeof makeQuote> =>
    makeQuote(words("screen"), words(`body ${index.toString()}`));
  const first = quote(0);
  if (first === undefined) return expect.unreachable();
  const once = addQuote([], first);
  expect(addQuote(once, first)).toBe(once);
  const full = ([1, 2, 3, 4, 5] as const).reduce((list, index) => {
    const next = quote(index);
    return next === undefined ? list : addQuote(list, next);
  }, once);
  expect(full).toHaveLength(5);
  expect(full.map((item) => item.text)).toStrictEqual([
    "body 0",
    "body 1",
    "body 2",
    "body 3",
    "body 4",
  ]);
});
