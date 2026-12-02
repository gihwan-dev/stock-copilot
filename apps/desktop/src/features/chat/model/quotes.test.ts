import { expect, test } from "vitest";
import { makeQuote, parseFreeText, type Quote } from "../../../shared/lib";
import { withoutSent } from "./quotes";

const quote = (body: "first" | "second" | "third"): Quote => {
  const source = parseFreeText("screen");
  const text = parseFreeText(body);
  const made =
    source.kind === "ok" && text.kind === "ok"
      ? makeQuote(source.value, text.value)
      : undefined;
  return made ?? expect.unreachable();
};

test("an accepted send removes only the quotes it carried", () => {
  const first = quote("first");
  const second = quote("second");
  const added = quote("third");
  expect(withoutSent([first, second, added], [first, second])).toStrictEqual([
    added,
  ]);
});

test("a second notice for the same send leaves the list untouched", () => {
  const first = quote("first");
  const kept = [quote("second")];
  expect(withoutSent(kept, [first])).toBe(kept);
  expect(withoutSent([], [first])).toStrictEqual([]);
});
