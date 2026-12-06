import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  listLoading: { ko: "종목을 불러오는 중이에요" as UiText },
  listEmpty: { ko: "표시할 종목이 없어요" as UiText },
  listError: { ko: "종목 목록을 불러오지 못했어요" as UiText },
  retry: { ko: "다시 시도" as UiText },
  holding: { ko: "보유" as UiText },
  watchlist: { ko: "관심" as UiText },
  open: { ko: "상세 보기" as UiText },
  addLabel: { ko: "관심 종목 추가 (종목 코드)" as UiText },
  addAction: { ko: "추가" as UiText },
  addInvalid: {
    ko: "종목 코드 6자리를 넣어 주세요. 미국 종목은 티커(예: AAPL)를 넣어 주세요." as UiText,
  },
  addFailed: { ko: "지금은 추가하지 못했어요. 다시 시도해 주세요." as UiText },
  removeAction: { ko: "관심 종목에서 빼기" as UiText },
  detailLoading: { ko: "종목 정보를 불러오는 중이에요" as UiText },
  detailEmpty: { ko: "이 종목의 시세가 아직 없어요" as UiText },
  detailError: { ko: "종목 정보를 불러오지 못했어요" as UiText },
  close: { ko: "닫기" as UiText },
  quoteTitle: { ko: "시세" as UiText },
  price: { ko: "현재가" as UiText },
  today: { ko: "오늘 등락" as UiText },
  todayUnknown: { ko: "등락 정보 없음" as UiText },
  quotedAt: { ko: "시세 시각" as UiText },
  chartTitle: { ko: "일봉 차트" as UiText },
  chartLabel: { ko: "일봉 차트" as UiText },
  chartEmpty: { ko: "차트로 그릴 일봉이 없어요" as UiText },
  holdingTitle: { ko: "내 보유" as UiText },
  newsTitle: { ko: "최근 뉴스" as UiText },
  newsEmpty: {
    ko: "최근 7일 동안 이 종목을 다룬 뉴스가 아직 없어요" as UiText,
  },
  newsOpen: { ko: "기사 열기" as UiText },
  holdingNone: { ko: "이 종목은 보유하고 있지 않아요" as UiText },
  quantity: { ko: "수량" as UiText },
  value: { ko: "평가 금액" as UiText },
  profit: { ko: "평가 손익" as UiText },
  stopLine: { ko: "추적 손절선" as UiText },
  stopGap: { ko: "현재가와 거리" as UiText },
  stopNote: {
    ko: "보유 뒤 가장 높았던 종가에서 최근 14일 평균 변동폭의 3배를 뺀 값이에요. 장 마감 종가가 이 아래로 내려가면 매도를 제안해요." as UiText,
  },
  stopBelow: {
    ko: "지금 가격이 손절선 아래예요. 장 마감 종가로 다시 판정해요." as UiText,
  },
  stopBreached: {
    ko: "마지막 장 마감 종가가 손절선 아래로 내려갔어요. 매도 판정 대상이에요." as UiText,
  },
  stopUnknown: { ko: "손절선을 아직 계산할 수 없어요" as UiText },
  thesisTitle: { ko: "논거 노트" as UiText },
  thesisLoading: { ko: "논거 노트를 불러오는 중이에요" as UiText },
  thesisEmpty: { ko: "아직 적힌 논거가 없어요" as UiText },
  thesisError: { ko: "논거 노트를 불러오지 못했어요" as UiText },
  thesisCurrent: { ko: "현재 노트" as UiText },
  thesisHistory: { ko: "바뀐 기록" as UiText },
  thesisTimeUnknown: { ko: "시각 기록 전" as UiText },
  confirmed: { ko: "확인됨" as UiText },
  needsReview: { ko: "확인 필요" as UiText },
  estimateTitle: { ko: "AI 확률 추정" as UiText },
  estimateRun: { ko: "지금 업데이트" as UiText },
  estimateCancel: { ko: "취소" as UiText },
  "estimate.idle": {
    ko: "이 종목만 지금 다시 추정할 수 있어요" as UiText,
  },
  "estimate.requesting": { ko: "곧 시작해요" as UiText },
  "estimate.queued": { ko: "곧 시작해요" as UiText },
  "estimate.running": { ko: "업데이트 중" as UiText },
  "estimate.waiting-busy": {
    ko: "다른 AI 작업이 끝나면 시작해요" as UiText,
  },
  "estimate.waiting-limit": { ko: "AI 한도가 풀리면 시작해요" as UiText },
  "estimate.waiting-unavailable": {
    ko: "AI를 쓸 수 있게 되면 시작해요" as UiText,
  },
  "estimate.updated": { ko: "방금 업데이트했어요" as UiText },
  "estimate.skipped": {
    ko: "시세나 자료가 부족해 이번에는 건너뛰었어요" as UiText,
  },
  "estimate.failed": { ko: "업데이트하지 못했어요" as UiText },
  "estimate.request-failed": { ko: "시작하지 못했어요" as UiText },
  "row.running": { ko: "업데이트 중" as UiText },
  "row.waiting": { ko: "업데이트 대기" as UiText },
  "row.failed": { ko: "업데이트 실패" as UiText },
} as const;

export type InstrumentsMessageKey = keyof typeof catalog;

export const instrumentsText = (
  key: InstrumentsMessageKey,
  locale: Locale,
): UiText => catalog[key][locale];
