import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  "disclosures.title": { ko: "중요 공시" as UiText },
  "disclosures.empty": { ko: "최근 하루 동안 중요 공시가 없어요" as UiText },
  "disclosures.error": { ko: "중요 공시를 불러오지 못했어요" as UiText },
  "disclosures.retry": { ko: "다시 시도" as UiText },
  "disclosures.urgent": { ko: "긴급" as UiText },
  "disclosures.high": { ko: "높음" as UiText },
  "disclosures.open": { ko: "공시 원문 열기" as UiText },
  "disclosures.refreshing": { ko: "공시 확인 중" as UiText },
} as const;

export type DisclosuresMessageKey = keyof typeof catalog;

export const disclosuresText = (
  key: DisclosuresMessageKey,
  locale: Locale,
): UiText => catalog[key][locale];
