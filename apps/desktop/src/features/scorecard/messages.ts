import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  "scorecard.title": { ko: "성적표" as UiText },
  "scorecard.loading": { ko: "성적표를 불러오는 중이에요" as UiText },
  "scorecard.empty": { ko: "아직 판정된 추정이 없어요" as UiText },
  "scorecard.error": { ko: "성적표를 불러오지 못했어요" as UiText },
  "scorecard.retry": { ko: "다시 시도" as UiText },
  "scorecard.asOf": { ko: "집계 기준" as UiText },
  "scorecard.combination": { ko: "모델·기간" as UiText },
  "scorecard.judged": { ko: "판정 건수" as UiText },
  "scorecard.pending": {
    ko: "판정 보류: 판정이 30건이 되기 전에는 결과를 단정하지 않아요." as UiText,
  },
  "scorecard.brier": { ko: "Brier 점수" as UiText },
  "scorecard.reliability": { ko: "신뢰도 도표 (구간별 실제 적중률)" as UiText },
  "scorecard.reliabilityEmpty": { ko: "도표로 그릴 구간이 없어요" as UiText },
  "scorecard.binsCaption": { ko: "확률 구간별 적중률과 건수" as UiText },
  "scorecard.bin": { ko: "확률 구간" as UiText },
  "scorecard.meanPrediction": { ko: "평균 예상" as UiText },
  "scorecard.hitRate": { ko: "실제 적중률" as UiText },
  "scorecard.count": { ko: "건수" as UiText },
  "scorecard.signalReturn": {
    ko: "신호를 따랐을 때의 수익률 (가상 청산)" as UiText,
  },
  "scorecard.benchmark": { ko: "벤치마크 수익률" as UiText },
  "scorecard.interval": { ko: "초과수익률 95% 신뢰구간" as UiText },
  "scorecard.intervalTo": { ko: "~" as UiText },
  "scorecard.edgeUnconfirmed": { ko: "우위 확인 안 됨" as UiText },
  "scorecard.comparisons": { ko: "비교한 모델·프롬프트 수" as UiText },
  "scorecard.notYet": { ko: "아직 계산되지 않았어요" as UiText },
  "scorecard.kind": { ko: "성적표 종류" as UiText },
  "scorecard.kindEstimate": { ko: "AI 추정" as UiText },
  "scorecard.kindRule": { ko: "규칙 신호" as UiText },
  "scorecard.ruleEmpty": { ko: "아직 기록된 규칙 신호가 없어요" as UiText },
  "scorecard.ruleError": {
    ko: "규칙 신호 성적을 불러오지 못했어요" as UiText,
  },
  "scorecard.ruleBuy": { ko: "매수 신호" as UiText },
  "scorecard.ruleSell": { ko: "매도 신호" as UiText },
  "scorecard.ruleSignals": { ko: "신호 수" as UiText },
  "scorecard.ruleHorizon5": { ko: "5거래일 뒤" as UiText },
  "scorecard.ruleHorizon20": { ko: "20거래일 뒤" as UiText },
  "scorecard.ruleHorizon60": { ko: "60거래일 뒤" as UiText },
  "scorecard.ruleResolved": { ko: "결과가 나온 신호" as UiText },
  "scorecard.rulePending": { ko: "기간이 아직 안 끝난 신호" as UiText },
  "scorecard.ruleUnavailable": {
    ko: "거래정지·가격 기록 없음 등으로 결과를 낼 수 없어 평균에서 뺀 신호" as UiText,
  },
  "scorecard.ruleTooFew": {
    ko: "아직 신호가 적어 수익률을 보이지 않아요. 결과가 이만큼 쌓이면 보여요:" as UiText,
  },
  "scorecard.ruleBuyStock": {
    ko: "산 뒤 종목 평균 수익률 (수수료·세금 뺀 값)" as UiText,
  },
  "scorecard.ruleSellStock": {
    ko: "판 뒤 종목 평균 수익률 (수수료·세금 빼지 않음)" as UiText,
  },
  "scorecard.ruleBenchmark": { ko: "같은 기간 지수 평균 수익률" as UiText },
  "scorecard.ruleBuyExcess": {
    ko: "종목이 지수보다 더 오른 폭 (종목 - 지수)" as UiText,
  },
  "scorecard.ruleSellExcess": {
    ko: "종목이 지수보다 덜 오른 폭 (지수 - 종목, 클수록 잘 판 것)" as UiText,
  },
  "scorecard.ruleBuyMae": {
    ko: "산 뒤 가장 깊었던 하락 폭 (평균)" as UiText,
  },
  "scorecard.ruleSellMae": {
    ko: "판 뒤 가장 크게 오른 폭 (평균)" as UiText,
  },
  "scorecard.ruleBuyInterval": {
    ko: "종목이 지수보다 더 오른 폭의 95% 범위" as UiText,
  },
  "scorecard.ruleSellInterval": {
    ko: "종목이 지수보다 덜 오른 폭의 95% 범위" as UiText,
  },
  "scorecard.ruleIntervalWaiting": {
    ko: "신호가 나온 날이 30일 이상 쌓이면 범위를 보여요" as UiText,
  },
  "scorecard.ruleEstimate": {
    ko: "신호 다음 거래일 시가에 사고팔았다고 가정한 값이에요. 지난 신호로 낸 평균이라 앞으로도 같다는 뜻은 아니에요." as UiText,
  },
  "scorecard.ruleOlder": {
    ko: "규칙이 바뀌기 전 신호는 빼고 봐요. 뺀 신호 수:" as UiText,
  },
  "scorecard.ruleByResponse": { ko: "내 반응별로 보기" as UiText },
  "scorecard.ruleExecuted": { ko: "주문한 신호" as UiText },
  "scorecard.ruleSkipped": { ko: "건너뛴 신호" as UiText },
  "scorecard.ruleUnanswered": { ko: "반응하지 않은 신호" as UiText },
  "scorecard.ruleExport": { ko: "평가용 기록 내보내기" as UiText },
  "scorecard.ruleExporting": {
    ko: "평가용 기록을 저장하는 중이에요" as UiText,
  },
  "scorecard.ruleExportHint": {
    ko: "매주 자동으로 최신 기록을 저장해요. 지금 바로 다시 저장할 수도 있어요." as UiText,
  },
  "scorecard.ruleExportDone": { ko: "평가용 기록을 저장했어요" as UiText },
  "scorecard.ruleExportCount": { ko: "저장한 기록 수" as UiText },
  "scorecard.ruleExportPath": { ko: "저장 위치" as UiText },
  "scorecard.ruleExportAt": { ko: "저장 시각" as UiText },
  "scorecard.ruleExportFailed": {
    ko: "평가용 기록을 내보내지 못했어요" as UiText,
  },
} as const;

export type ScorecardMessageKey = keyof typeof catalog;

export const scorecardText = (
  key: ScorecardMessageKey,
  locale: Locale,
): UiText => catalog[key][locale];
