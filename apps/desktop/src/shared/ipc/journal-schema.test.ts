import { expect, test } from "vitest";
import { settleJournal, settleJournalWritten } from "./journal-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

test("the journal groups entries by day and keeps the as-of time", () => {
  const result = settleJournal({
    status: "ok",
    data: wire(responses.getJournal),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.asOf).toBe(responses.getJournal.as_of);
  expect(result.value.days.map((day) => day.date)).toStrictEqual(
    responses.getJournal.days.map((day) => day.date),
  );
  expect(result.value.days[0]?.entries.map((entry) => entry.id)).toStrictEqual([
    "3",
    "4",
  ]);
  expect(new Set(result.value.days.map((day) => day.id)).size).toBe(
    responses.getJournal.days.length,
  );
});

test("a journal with no as-of time and no days is accepted", () => {
  const result = settleJournal({
    status: "ok",
    data: wire({ as_of: null, days: [] }),
  });
  expect(result).toStrictEqual({
    kind: "ok",
    value: { asOf: undefined, days: [] },
  });
});

test("a day without entries, an empty note, or an unknown field is rejected", () => {
  const [day] = responses.getJournal.days;
  const [entry] = day.entries;
  const broken = [
    { as_of: null, days: [{ ...day, entries: [] }] },
    { as_of: null, days: [{ ...day, entries: [{ ...entry, text: "" }] }] },
    { as_of: null, days: [], extra: 1 },
    { as_of: null, days: [{ ...day, entries: [{ ...entry, writer: "ai" }] }] },
  ];
  expect(
    broken.map((data) => settleJournal({ status: "ok", data: wire(data) })),
  ).toStrictEqual(
    broken.map(() => ({ kind: "err", error: { kind: "invalid-response" } })),
  );
});

test("a written entry reports its day and the saved entry", () => {
  const result = settleJournalWritten({
    status: "ok",
    data: wire(responses.addJournalEntry),
  });
  expect(result).toStrictEqual({
    kind: "ok",
    value: {
      date: responses.addJournalEntry.date,
      entry: {
        id: responses.addJournalEntry.entry.id,
        text: responses.addJournalEntry.entry.text,
        writtenAt: responses.addJournalEntry.entry.written_at,
        symbols: [],
        reviews: [],
      },
    },
  });
});
