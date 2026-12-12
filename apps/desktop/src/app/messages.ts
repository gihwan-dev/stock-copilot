import type { UiText } from "../shared/lib";

type Locale = "ko";

const catalog = {
  "frame.overview": { ko: "총평가" as UiText },
  "frame.positions": { ko: "보유 종목" as UiText },
  "frame.briefing": { ko: "오늘 브리핑" as UiText },
  "frame.signals": { ko: "신호" as UiText },
  "frame.allocation": { ko: "자산배분과 쏠림" as UiText },
  "frame.holdings": { ko: "보유 자산 평가" as UiText },
  "frame.candidates": { ko: "새 종목 후보" as UiText },
  "frame.economy": { ko: "경제와 산업 동향" as UiText },
  "frame.journal": { ko: "투자 일지" as UiText },
  "frame.asOf": { ko: "기준 시각" as UiText },
  "frame.connection.live": { ko: "실시간 조회" as UiText },
  "frame.connection.stored": { ko: "저장된 자료" as UiText },
  "frame.holding": { ko: "보유 종목" as UiText },
  "frame.suspended": { ko: "거래 정지" as UiText },
  "frame.instrument": { ko: "종목별 비중 항목" as UiText },
  "frame.sector": { ko: "업종별 비중 항목" as UiText },
  "frame.level.warning": { ko: "비중 주의" as UiText },
  "frame.level.over-cap": { ko: "비중 상한 초과" as UiText },
  "frame.concentrated": { ko: "쏠림 있음" as UiText },
  "frame.balanced": { ko: "쏠림 없음" as UiText },
  "frame.buy": { ko: "매수 신호" as UiText },
  "frame.sell": { ko: "매도 신호" as UiText },
  "frame.signalId": { ko: "신호 ID" as UiText },
  "frame.rationale": { ko: "근거" as UiText },
  "frame.counter": { ko: "반론" as UiText },
  "frame.briefingId": { ko: "브리핑 ID" as UiText },
  "frame.finishedAt": { ko: "완료 시각" as UiText },
  "frame.briefing.morning": { ko: "장 전 브리핑" as UiText },
  "frame.briefing.closing-review": { ko: "장 마감 리뷰" as UiText },
  "frame.briefing.pre-us-market": { ko: "미국장 전 점검" as UiText },
  "frame.briefingFailed": { ko: "브리핑을 만들지 못했어요" as UiText },
  "frame.symbol": { ko: "종목 코드" as UiText },
  "frame.empty": { ko: "아직 표시할 내용이 없어요" as UiText },
  "dock.briefingChecking": { ko: "브리핑 확인 중" as UiText },
  "dock.disclosuresChecking": { ko: "공시 확인 중" as UiText },
  "dock.weeklyRunning": { ko: "주간 점검 중" as UiText },
  "dock.weeklyChecking": { ko: "점검 확인 중" as UiText },
  "dock.signalsChecking": { ko: "신호 확인 중" as UiText },
  "dock.scorecardChecking": { ko: "평가표 확인 중" as UiText },
} as const;

export type AppMessageKey = keyof typeof catalog;

export const appText = (key: AppMessageKey, locale: Locale): UiText =>
  catalog[key][locale];
