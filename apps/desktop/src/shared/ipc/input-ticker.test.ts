import { expect, test } from "vitest";
import {
  parseInputValue,
  type BrandError,
  type InputValue,
  type Result,
  type Ticker,
} from "../lib";
import { parseInputTicker } from "./input-ticker";
import { newsSettingsSchema } from "./news-schema";
import { parseTickerField } from "./schema";
import { responses } from "./testing/responses";

type Typed = Result<InputValue, BrandError>;

const read = (typed: Typed): Ticker | "err" => {
  if (typed.kind === "err") return "err";
  const parsed = parseInputTicker(typed.value);
  return parsed.kind === "ok" ? parsed.value : "err";
};

const field = (typed: Typed): Ticker | "err" => {
  if (typed.kind === "err") return "err";
  const parsed = parseTickerField(typed.value);
  return parsed.kind === "ok" ? parsed.value : "err";
};

test("parseInputTicker takes Korean six-character codes and US tickers", () => {
  const accepted = [
    "005930",
    "00104K",
    "AAPL",
    "F",
    "GOOGL",
    "BRK.B",
    "BF-B",
    "BRK.BB",
  ];
  expect(accepted.map((text) => read(parseInputValue(text)))).toStrictEqual(
    accepted,
  );
});

test("parseInputTicker refuses what is neither a Korean code nor a US ticker", () => {
  expect(
    [
      "",
      "12",
      "12345",
      "1234567",
      "A1",
      "AAPL1",
      "ABCDEFG",
      "BRK.",
      ".B",
      "BRK..B",
      "BRK.B.C",
      "BRK.ABC",
      "BRK/B",
      "BRK B",
      "AAPL,MSFT",
      "\uFF21\uFF21\uFF30\uFF2C",
      "AAPL\nMSFT",
    ].map((text) => read(parseInputValue(text))),
  ).toStrictEqual(Array.from({ length: 17 }, () => "err"));
});

test("parseInputTicker trims and upper-cases what the user typed", () => {
  expect(
    [" aapl ", "brk.b", "00104k", "\t005930\n"].map((text) =>
      read(parseInputValue(text)),
    ),
  ).toStrictEqual(["AAPL", "BRK.B", "00104K", "005930"]);
});

test("parseInputTicker refuses letters that only become ASCII when upper-cased", () => {
  expect(
    [
      "\u00DF",
      "\u017F",
      "\uFB01",
      "\u0131",
      "a\u00DF",
      "brk.\u017F",
      "0059K\u017F",
      "\uFB01\uFB01",
    ].map((text) => read(parseInputValue(text))),
  ).toStrictEqual(Array.from({ length: 8 }, () => "err"));
  expect(
    ["ss", "s", "fi", "i"].map((text) => read(parseInputValue(text))),
  ).toStrictEqual(["SS", "S", "FI", "I"]);
});

test("parseInputTicker caps the US ticker body at five letters", () => {
  expect(
    ["ABCDE", "ABCDE.B", "ABCDE-BB"].map((text) => read(parseInputValue(text))),
  ).toStrictEqual(["ABCDE", "ABCDE.B", "ABCDE-BB"]);
  expect(
    ["ABCDEF.B", "ABCDEF-B", "ABCDEFG", "ABCDEFG.B"].map((text) =>
      read(parseInputValue(text)),
    ),
  ).toStrictEqual(Array.from({ length: 4 }, () => "err"));
});

test("the alias field takes the same codes as the watchlist input", () => {
  expect(
    ["005930", "AAPL", "brk.b", "12"].map((text) =>
      field(parseInputValue(text)),
    ),
  ).toStrictEqual(["005930", "AAPL", "BRK.B", "err"]);
});

test("news settings with an alias for a US ticker still open", () => {
  const parsed = newsSettingsSchema.safeParse({
    ...responses.getNewsSettings,
    aliases: [
      { alias: "SAMSUNG", ticker: "005930" },
      { alias: "APPLE", ticker: "AAPL" },
      { alias: "BERKSHIRE", ticker: "BRK.B" },
    ],
  });
  expect(parsed.success).toBe(true);
  if (!parsed.success) return;
  expect(parsed.data.aliases.map((row) => row.ticker)).toStrictEqual([
    "005930",
    "AAPL",
    "BRK.B",
  ]);
  expect(
    newsSettingsSchema.safeParse({
      ...responses.getNewsSettings,
      aliases: [{ alias: "BAD", ticker: "A B" }],
    }).success,
  ).toBe(false);
});
