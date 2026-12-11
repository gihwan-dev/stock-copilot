import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  "journal.composerLabel": { ko: "오늘 일지" as UiText },
  "journal.placeholder": {
    ko: "오늘 든 생각을 그냥 적어 두세요" as UiText,
  },
  "journal.hint": { ko: "Enter 저장 · Shift+Enter 줄바꿈" as UiText },
  "journal.save": { ko: "저장" as UiText },
  "journal.saving": { ko: "저장 중" as UiText },
  "journal.note": {
    ko: "채팅에서 물어보면 AI가 이 일지를 읽고 참고해요." as UiText,
  },
  "journal.saveFailed": {
    ko: "저장하지 못했어요. 적은 글은 그대로 두었어요." as UiText,
  },
  "journal.tooLong": {
    ko: "한 번에 4,000자까지 적을 수 있어요. 나눠서 적어 주세요." as UiText,
  },
  "journal.asOf": { ko: "기준" as UiText },
  "journal.checking": { ko: "일지 확인 중" as UiText },
  "journal.writing": { ko: "일지 저장 중" as UiText },
  "journal.emptyTitle": { ko: "아직 적은 일지가 없어요" as UiText },
  "journal.emptyBody": {
    ko: "그날그날 떠오른 생각을 적어 두면 날짜별로 모아 보여 드려요." as UiText,
  },
  "journal.errorTitle": { ko: "일지를 불러오지 못했어요" as UiText },
  "journal.retry": { ko: "다시 시도" as UiText },
  "journal.loading": { ko: "일지를 불러오는 중" as UiText },
} as const;

export type JournalMessageKey = keyof typeof catalog;

export const journalText = (key: JournalMessageKey, locale: Locale): UiText =>
  catalog[key][locale];
