import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  "journal.composerLabel": { ko: "오늘 일지" as UiText },
  "journal.placeholder": {
    ko: "오늘 든 생각을 그냥 적어 두세요" as UiText,
  },
  "journal.hint": { ko: "Enter 저장 · Shift+Enter 줄바꿈" as UiText },
  "journal.save": { ko: "저장" as UiText },
  "journal.saving": { ko: "저장 중" as UiText },
  "journal.saveFailed": {
    ko: "저장하지 못했어요. 적은 글은 그대로 두었어요." as UiText,
  },
  "journal.tooLong": {
    ko: "한 번에 4,000자까지 적을 수 있어요. 나눠서 적어 주세요." as UiText,
  },
  "journal.asOf": { ko: "마지막 기록" as UiText },
  "journal.checking": { ko: "일지 확인 중" as UiText },
  "journal.writing": { ko: "일지 저장 중" as UiText },
  "journal.emptyTitle": { ko: "아직 적은 일지가 없어요" as UiText },
  "journal.emptyBody": {
    ko: "그날그날 떠오른 생각을 적어 두면 날짜별로 모아 보여 드려요." as UiText,
  },
  "journal.errorTitle": { ko: "일지를 불러오지 못했어요" as UiText },
  "journal.retry": { ko: "일지 다시 불러오기" as UiText },
  "journal.note": {
    ko: "채팅에서 부탁하면 AI가 이 일지를 읽고 글 아래에 리뷰를 달아요." as UiText,
  },
  "journal.review": { ko: "AI 리뷰" as UiText },
  "journal.symbols": { ko: "종목" as UiText },
  "journal.remove": { ko: "지우기" as UiText },
  "journal.removeLabel": { ko: "이 글 지우기" as UiText },
  "journal.removeTitle": { ko: "이 글을 지울까요?" as UiText },
  "journal.removeConfirm": {
    ko: "글 아래에 달린 리뷰도 함께 지워지고, 되돌릴 수 없어요." as UiText,
  },
  "journal.removeCancel": { ko: "취소" as UiText },
  "journal.removing": { ko: "일지 지우는 중" as UiText },
  "journal.reviewing": { ko: "AI가 일지 리뷰 쓰는 중" as UiText },
  "journal.folderLabel": { ko: "다른 AI 도구가 읽는 사본" as UiText },
  "journal.folderNote": {
    ko: "날짜별 Markdown 파일로 저장할 때마다 새로 써요. 읽기 전용이에요." as UiText,
  },
  "journal.folderLoading": { ko: "사본 위치 확인 중" as UiText },
  "journal.folderMissing": {
    ko: "사본 위치를 찾지 못했어요." as UiText,
  },
  "journal.folderOpen": { ko: "폴더 열기" as UiText },
  "journal.folderOpenFailed": {
    ko: "폴더를 열지 못했어요. 잠시 뒤 다시 열어 주세요." as UiText,
  },
  "journal.removeFailed": {
    ko: "글을 지우지 못했어요. 잠시 뒤 다시 지워 주세요." as UiText,
  },
} as const;

export type JournalMessageKey = keyof typeof catalog;

export const journalText = (key: JournalMessageKey, locale: Locale): UiText =>
  catalog[key][locale];
