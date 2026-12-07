import { expect, test } from "vitest";
import { settleImportantDisclosures } from "./disclosures-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const httpsCard = {
  url: "https://kind.krx.co.kr/common/disclsviewer.do?method=search&acptno=202612090001",
  symbol: "000660",
  name: "Sample Hynix",
  title: "Trading Halt Notice",
  level: "urgent",
  recorded_at: "2026-12-09T20:50:00+09:00",
};

const httpCard = {
  url: "http://kind.krx.co.kr/common/disclsviewer.do?method=search&acptno=202612090002",
  symbol: "005930",
  name: "Sample Electronics",
  title: "Paid-in Capital Increase",
  level: "high",
  recorded_at: "2026-12-09T20:59:00+09:00",
};

const scriptCard = {
  ...httpCard,
  url: "javascript:alert(1)",
  symbol: "035420",
  title: "Convertible Bond Issue",
};

test("non-https disclosure links degrade to undefined while keeping all cards", () => {
  const result = settleImportantDisclosures({
    status: "ok",
    data: wire({ cards: [httpsCard, httpCard, scriptCard] }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.cards.map((card) => card.url)).toStrictEqual([
    httpsCard.url,
    undefined,
    undefined,
  ]);
  expect(result.value.cards.map((card) => card.title)).toStrictEqual([
    httpsCard.title,
    httpCard.title,
    scriptCard.title,
  ]);
  expect(new Set(result.value.cards.map((card) => card.id)).size).toBe(3);
});

test("unknown disclosure level still rejects the whole response", () => {
  const result = settleImportantDisclosures({
    status: "ok",
    data: wire({ cards: [{ ...httpsCard, level: "normal" }] }),
  });
  expect(result.kind).toBe("err");
});

test("recorded empty disclosure response parses cleanly", () => {
  const result = settleImportantDisclosures({
    status: "ok",
    data: wire(responses.getImportantDisclosures),
  });
  expect(result.kind === "ok" ? result.value.cards : undefined).toStrictEqual(
    [],
  );
});
