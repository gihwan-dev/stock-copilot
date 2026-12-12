import { expect, test } from "vitest";
import { settleJournal, settleJournalRemoved } from "./journal-schema";
import type { JournalView } from "./journal-views";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const [recordedToday, recordedYesterday] = responses.getJournal.days;

const settled = (): JournalView | undefined => {
  const result = settleJournal({
    status: "ok",
    data: wire(responses.getJournal),
  });
  return result.kind === "ok" ? result.value : undefined;
};

test("reviews stay under the note they belong to", () => {
  const today = settled()?.days[0];
  const review = recordedToday.entries[1].reviews[0];
  expect(today?.entries[1]?.reviews).toStrictEqual([
    { id: review.id, text: review.text, writtenAt: review.written_at },
  ]);
  expect(today?.entries[0]?.reviews).toStrictEqual([]);
});

test("linked instruments stay under the note they were found in", () => {
  const yesterday = settled()?.days[1];
  expect(yesterday?.entries[1]?.symbols).toStrictEqual(
    recordedYesterday.entries[1].symbols,
  );
  expect(
    yesterday?.entries[1]?.symbols.map((item) => item.symbol),
  ).toStrictEqual(["005930", "069500"]);
});

test("a malformed review, an unknown market or a note without the new lists is rejected", () => {
  const entry = recordedYesterday.entries[1];
  const [symbol] = entry.symbols;
  const review = recordedToday.entries[1].reviews[0];
  const broken = [
    { ...entry, reviews: [{ ...review, text: "" }] },
    { ...entry, reviews: [{ ...review, author: "ai" }] },
    { ...entry, symbols: [{ ...symbol, market: "JP" }] },
    { ...entry, symbols: [{ ...symbol, name: "" }] },
    {
      id: entry.id,
      text: entry.text,
      written_at: entry.written_at,
      reviews: entry.reviews,
    },
    {
      id: entry.id,
      text: entry.text,
      written_at: entry.written_at,
      symbols: entry.symbols,
    },
  ];
  expect(
    broken.map((note) =>
      settleJournal({
        status: "ok",
        data: wire({
          as_of: null,
          days: [{ ...recordedYesterday, entries: [note] }],
        }),
      }),
    ),
  ).toStrictEqual(
    broken.map(() => ({ kind: "err", error: { kind: "invalid-response" } })),
  );
});

test("a removal reports the note and whether it was still there", () => {
  expect(
    settleJournalRemoved({
      status: "ok",
      data: wire(responses.deleteJournalEntry),
    }),
  ).toStrictEqual({
    kind: "ok",
    value: { entryId: "4", outcome: "removed" },
  });
  expect(
    ["already-gone", "kept"].map((outcome) =>
      settleJournalRemoved({
        status: "ok",
        data: wire({ entry_id: "4", outcome }),
      }),
    ),
  ).toStrictEqual([
    { kind: "ok", value: { entryId: "4", outcome: "already-gone" } },
    { kind: "err", error: { kind: "invalid-response" } },
  ]);
});
