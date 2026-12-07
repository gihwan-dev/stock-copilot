import { expect, test } from "vitest";
import { settleImportantDisclosures } from "./disclosures-schema";
import { wire } from "./schema";
import { responses } from "./testing/responses";

const baseCard = {
  symbol: "005930",
  name: "Sample Electronics",
  title: "Paid-in Capital Increase",
  level: "high",
  recorded_at: "2026-12-09T20:59:00+09:00",
};

const httpsCard = {
  ...baseCard,
  url: "https://kind.krx.co.kr/common/disclsviewer.do?method=search&acptno=202612090001",
  symbol: "000660",
  name: "Sample Hynix",
  title: "Trading Halt Notice",
  level: "urgent",
  recorded_at: "2026-12-09T20:50:00+09:00",
};

test("non-https, script, data, empty, and malformed links degrade to undefined", () => {
  const cards = [
    httpsCard,
    { ...baseCard, url: "http://kind.krx.co.kr/discls/1" },
    { ...baseCard, url: "javascript:alert(1)" },
    { ...baseCard, url: "data:text/html,<script>alert(1)</script>" },
    { ...baseCard, url: "" },
    { ...baseCard, url: "not-a-url" },
  ];
  const result = settleImportantDisclosures({
    status: "ok",
    data: wire({ cards }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(result.value.cards.map((card) => card.url)).toStrictEqual([
    httpsCard.url,
    undefined,
    undefined,
    undefined,
    undefined,
    undefined,
  ]);
  expect(new Set(result.value.cards.map((card) => card.id)).size).toBe(6);
});

test("two degraded cards with identical metadata keep distinct ids", () => {
  const cards = [
    { ...baseCard, url: "http://kind.krx.co.kr/discls/a" },
    { ...baseCard, url: "http://kind.krx.co.kr/discls/b" },
    { ...baseCard, url: "" },
    { ...baseCard, url: "" },
  ];
  const result = settleImportantDisclosures({
    status: "ok",
    data: wire({ cards }),
  });
  expect(result.kind).toBe("ok");
  if (result.kind !== "ok") return;
  expect(new Set(result.value.cards.map((card) => card.id)).size).toBe(4);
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
