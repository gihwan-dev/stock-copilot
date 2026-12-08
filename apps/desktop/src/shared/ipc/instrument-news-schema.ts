import { z } from "zod";
import { externalUrlSchema, freeTextSchema, parseEntityId, text } from "../lib";
import type { InstrumentNewsLine } from "./estimate-views";
import { uiFreeText, wireTimestamp } from "./wire-values";

const newsSourceKeys = {
  Hankyung: "source.hankyung",
  Maekyung: "source.maekyung",
  Yonhap: "source.yonhap",
  Edaily: "source.edaily",
  SegyeFinance: "source.segye-finance",
  BankOfKorea: "source.bank-of-korea",
  FederalReserve: "source.federal-reserve",
  GoogleNews: "source.google-news",
  YahooFinance: "source.yahoo-finance",
} as const;

const newsLinkSchema = z.union([
  externalUrlSchema,
  z.unknown().transform((): undefined => undefined),
]);

const newsSource = z.enum([
  "Hankyung",
  "Maekyung",
  "Yonhap",
  "Edaily",
  "SegyeFinance",
  "BankOfKorea",
  "FederalReserve",
  "GoogleNews",
  "YahooFinance",
]);

export const instrumentNewsSchema = z
  .strictObject({
    title: freeTextSchema,
    source: newsSource,
    published_at: wireTimestamp,
    url: newsLinkSchema,
  })
  .transform((raw, context): InstrumentNewsLine => {
    const id = parseEntityId(`${raw.published_at}|${raw.title}`);
    if (id.kind === "err") {
      context.addIssue({ code: "custom", message: "news" });
      return z.NEVER;
    }
    return {
      id: id.value,
      title: raw.title,
      source: uiFreeText(text(newsSourceKeys[raw.source], "ko")),
      publishedAt: raw.published_at,
      url: raw.url,
    };
  });
