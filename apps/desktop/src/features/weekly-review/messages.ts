import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  "weeklyReview.title": { ko: "주간 점검" as UiText },
  "weeklyReview.emptyTitle": { ko: "아직 주간 점검 결과가 없어요" as UiText },
  "weeklyReview.emptyBody": {
    ko: "토요일 오전마다 자산 쏠림과 투자 원칙을 점검해 정리해요." as UiText,
  },
  "weeklyReview.errorTitle": {
    ko: "주간 점검을 불러오지 못했어요" as UiText,
  },
  "weeklyReview.retry": { ko: "다시 시도" as UiText },
  "weeklyReview.refreshing": { ko: "점검 확인 중" as UiText },
  "weeklyReview.running": { ko: "주간 점검 만드는 중" as UiText },
  "weeklyReview.weekLabel": { ko: "기준일" as UiText },
  "weeklyReview.clearBadge": { ko: "이상 없음" as UiText },
  "weeklyReview.attentionBadge": { ko: "확인 필요" as UiText },
  "weeklyReview.unavailableBadge": { ko: "점검 보류" as UiText },
  "weeklyReview.clearBody": {
    ko: "쏠림이나 투자 원칙 위반이 확인되지 않았어요." as UiText,
  },
  "weeklyReview.scorecardRefreshed": { ko: "성적표 갱신 완료" as UiText },
  "weeklyReview.scorecardFailed": { ko: "성적표 갱신 실패" as UiText },
  "weeklyReview.narrativeInterrupted": {
    ko: "채팅이 우선이라 요약을 마치지 못했어요." as UiText,
  },
  "weeklyReview.narrativeUnavailable": {
    ko: "이번 주 요약을 만들지 못했어요." as UiText,
  },
  "weeklyReview.narrativeRejected": {
    ko: "이번 주 요약을 표시하지 않았어요." as UiText,
  },
  "weeklyReview.countUnit": { ko: "개 종목" as UiText },
  "weeklyReview.finding.instrument-cap": {
    ko: "한 종목 비중 상한을 넘었어요" as UiText,
  },
  "weeklyReview.finding.instrument-warning": {
    ko: "한 종목 비중이 주의 기준을 넘었어요" as UiText,
  },
  "weeklyReview.finding.sector-cap": {
    ko: "한 업종 비중 상한을 넘었어요" as UiText,
  },
  "weeklyReview.finding.excluded-sector": {
    ko: "제외한 업종을 보유하고 있어요" as UiText,
  },
  "weeklyReview.finding.excluded-type": {
    ko: "제외한 상품 유형을 보유하고 있어요" as UiText,
  },
  "weeklyReview.finding.excluded-non-common-share": {
    ko: "보통주 외 종목을 보유하고 있어요" as UiText,
  },
  "weeklyReview.finding.sector-unassigned-holdings": {
    ko: "업종이 확인되지 않은 보유 종목이 있어요" as UiText,
  },
  "weeklyReview.finding.minimum-cash": {
    ko: "최소 현금 비중보다 현금이 적어요" as UiText,
  },
  "weeklyReview.finding.concentration-warning": {
    ko: "보유 종목 수가 적어 쏠림 주의가 필요해요" as UiText,
  },
  "weeklyReview.finding.concentration-unavailable": {
    ko: "분산 상태를 아직 계산하지 못했어요" as UiText,
  },
  "weeklyReview.finding.unresolved-principles": {
    ko: "아직 확인하지 않은 투자 원칙이 있어요" as UiText,
  },
  "weeklyReview.finding.valuation-unavailable": {
    ko: "보유 자산을 모두 계산하지 못해 점검을 마칠 수 없어요" as UiText,
  },
  "weeklyReview.securityType.stock": { ko: "국내 주식" as UiText },
  "weeklyReview.securityType.foreign-stock": { ko: "해외 주식" as UiText },
  "weeklyReview.securityType.depositary-receipt": { ko: "예탁증서" as UiText },
  "weeklyReview.securityType.infrastructure-fund": {
    ko: "인프라 펀드" as UiText,
  },
  "weeklyReview.securityType.reit": { ko: "리츠" as UiText },
  "weeklyReview.securityType.etf": { ko: "국내 ETF" as UiText },
  "weeklyReview.securityType.foreign-etf": { ko: "해외 ETF" as UiText },
  "weeklyReview.securityType.etn": { ko: "ETN" as UiText },
  "weeklyReview.securityType.stock-warrants": { ko: "신주인수권" as UiText },
} as const;

export type WeeklyReviewMessageKey = keyof typeof catalog;

export const weeklyReviewText = (
  key: WeeklyReviewMessageKey,
  locale: Locale,
): UiText => catalog[key][locale];
