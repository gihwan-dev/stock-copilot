import type { Locale, UiText } from "../../shared/lib";

const catalog = {
  title: { ko: "신호" as UiText },
  evaluatedAtTag: { ko: "판정 기준" as UiText },
  openOrders: { ko: "주문 내역" as UiText },
  loading: { ko: "신호를 불러오는 중이에요" as UiText },
  emptyTitle: { ko: "지금은 신호가 없어요" as UiText },
  emptyBody: {
    ko: "종목 분류와 근거 자료를 확인하고 매수·매도 조건을 충족하면 신호가 표시돼요." as UiText,
  },
  errorTitle: { ko: "신호를 불러오지 못했어요" as UiText },
  retry: { ko: "다시 시도" as UiText },
  refreshing: { ko: "신호 확인 중" as UiText },
  buy: { ko: "매수 신호" as UiText },
  sell: { ko: "매도 신호" as UiText },
  factsTitle: { ko: "앱이 계산한 값" as UiText },
  reasonsTitle: { ko: "AI가 낸 근거" as UiText },
  price: { ko: "현재가" as UiText },
  priceUnknown: { ko: "시세를 받지 못했어요" as UiText },
  sizingPending: {
    ko: "수량과 금액은 주문할 때 최신 호가로 계산해요." as UiText,
  },
  sizingNoProposal: {
    ko: "아직 주문 제안이 없어 수량과 금액을 계산하지 않았어요." as UiText,
  },
  sizingUnreadable: {
    ko: "주문 제안을 읽지 못해 수량과 금액을 보여 드릴 수 없어요." as UiText,
  },
  sizingPriceUnknown: {
    ko: "현재가를 받지 못해 금액을 계산할 수 없어요." as UiText,
  },
  sizingNotComputable: {
    ko: "이 주문은 수량과 금액을 미리 계산할 수 없어요." as UiText,
  },
  sizingInsufficientCash: {
    ko: "매수 가능 금액보다 큰 주문이에요. 이대로는 주문이 거절돼요." as UiText,
  },
  sizingSellExceedsHolding: {
    ko: "보유 수량보다 많이 파는 주문이에요. 이대로는 주문이 거절돼요." as UiText,
  },
  costsUnknown: { ko: "수수료 정보를 받지 못해 계산할 수 없어요" as UiText },
  weightInsufficientCash: {
    ko: "매수 가능 금액보다 큰 주문이라 계산할 수 없어요" as UiText,
  },
  weightSellExceedsHolding: {
    ko: "보유 수량보다 많이 파는 주문이라 계산할 수 없어요" as UiText,
  },
  weightAccountUnreadable: {
    ko: "계좌·환율 정보를 읽지 못해 계산할 수 없어요" as UiText,
  },
  weightNotComputable: {
    ko: "이 주문은 주문 후 비중을 미리 계산할 수 없어요" as UiText,
  },
  quantity: { ko: "수량" as UiText },
  amount: { ko: "금액" as UiText },
  amountEstimated: { ko: "예상 금액(현재가 기준)" as UiText },
  costs: { ko: "예상 수수료·세금" as UiText },
  weightAfter: { ko: "주문 후 비중" as UiText },
  aiProbability: { ko: "AI가 낸 확률" as UiText },
  trackedProbability: { ko: "실제 적중률을 반영한 확률" as UiText },
  threshold: { ko: "기준 확률" as UiText },
  binHitRate: { ko: "이 확률 구간의 과거 적중률" as UiText },
  binHitRateNone: { ko: "아직 판정된 기록이 없어요" as UiText },
  binCount: { ko: "판정 건수" as UiText },
  metConditions: { ko: "충족한 조건" as UiText },
  allConditionsMet: { ko: "매수 조건 6개를 모두 충족했어요" as UiText },
  ruleReasonsTitle: { ko: "AI 참고 의견" as UiText },
  ruleReasonsNotice: {
    ko: "신호는 위 조건으로 정했어요. 아래는 AI가 참고로 남긴 의견이라 신호와 다를 수 있어요." as UiText,
  },
  conditionCloseAboveLongAverage: {
    ko: "종가가 60일 평균보다 높아요" as UiText,
  },
  conditionShortAverageAboveLong: {
    ko: "20일 평균이 60일 평균보다 높아요" as UiText,
  },
  conditionNearYearHigh: { ko: "52주 최고가의 90% 이상이에요" as UiText },
  conditionIndexOutperformance: {
    ko: "20일 수익률이 지수보다 높아요" as UiText,
  },
  conditionSqueezeBreakout: {
    ko: "변동성이 줄어든 뒤 20일 최고가를 넘었어요" as UiText,
  },
  conditionNoRiskDisclosure: {
    ko: "최근 30일 동안 위험 공시가 없어요" as UiText,
  },
  trailingStopLine: { ko: "매도: 추적 손절선" as UiText },
  rationale: { ko: "근거" as UiText },
  counterargument: { ko: "반대 논거" as UiText },
  sources: { ko: "출처" as UiText },
  noSources: { ko: "출처 없음" as UiText },
  externalOnly: {
    ko: "근거가 뉴스·웹·공시 같은 외부 출처뿐이에요. 직접 확인해 주세요." as UiText,
  },
  sourceWeb: { ko: "웹" as UiText },
  sourceNews: { ko: "뉴스" as UiText },
  sourceDisclosure: { ko: "공시" as UiText },
  marketClosed: { ko: "장 열리면 확인" as UiText },
  marketClosedBody: {
    ko: "장이 열리면 그때 가격으로 다시 확인해 주문 카드로 바꿔 드려요." as UiText,
  },
  order: { ko: "주문" as UiText },
  outcomeRequested: {
    ko: "주문을 보냈어요. 체결은 토스증권 앱에서 확인할 수 있어요." as UiText,
  },
  retryReceipt: { ko: "접수 다시 확인" as UiText },
  outcomeFrozen: {
    ko: "직전 주문의 접수 여부가 확인될 때까지 같은 종목의 새 주문을 막아 두었어요." as UiText,
  },
  outcomeUnknown: {
    ko: "주문 결과를 아직 확인하지 못했어요. 토스증권 앱의 주문 내역을 확인해 주세요." as UiText,
  },
  outcomeDenied: { ko: "본인 확인을 하지 않아 주문하지 않았어요." as UiText },
  outcomeSwitchOff: {
    ko: "주문 기능이 꺼져 있어요. 설정에서 주문 켜기를 켜 주세요." as UiText,
  },
  outcomeHourly: {
    ko: "한 시간에 낼 수 있는 주문 수를 넘었어요. 잠시 뒤에 다시 해 주세요." as UiText,
  },
  outcomeClosed: {
    ko: "지금은 장이 닫혀 있어요. 장이 열리면 다시 해 주세요." as UiText,
  },
  outcomeBusy: {
    ko: "다른 확인 창이 열려 있어요. 그 창을 닫고 다시 해 주세요." as UiText,
  },
  outcomeCooldown: {
    ko: "방금 취소한 주문이라 잠시 뒤에 다시 할 수 있어요." as UiText,
  },
  outcomeConsumed: { ko: "이미 보낸 주문이에요." as UiText },
  outcomeGone: {
    ko: "이 제안은 더 이상 유효하지 않아요. 새 신호가 오면 다시 알려 드릴게요." as UiText,
  },
  outcomeChanged: {
    ko: "가격이나 잔고가 바뀌어 주문하지 않았어요. 카드를 새로 확인해 주세요." as UiText,
  },
  outcomeHighValue: {
    ko: "토스증권이 고액 주문 확인을 요구해 주문하지 못했어요. 토스증권 앱에서 직접 주문해 주세요." as UiText,
  },
  outcomeBroker: {
    ko: "토스증권이 주문을 받지 않았어요. 토스증권 앱에서 계좌와 종목 상태를 확인해 주세요." as UiText,
  },
  outcomeUnavailable: {
    ko: "지금은 주문할 수 없어요. 잠시 뒤에 다시 해 주세요." as UiText,
  },
  outcomeOther: {
    ko: "주문하지 못했어요. 잠시 뒤에 다시 해 주세요." as UiText,
  },
  switchOff: {
    ko: '주문 기능이 꺼져 있어요. 설정 > 기본의 "주문 켜기"를 켜면 이 카드에서 주문할 수 있어요.' as UiText,
  },
  confirmSkip: { ko: "넘기기 확인" as UiText },
  skip: { ko: "넘기기" as UiText },
  skipReason: { ko: "넘기는 이유 (선택)" as UiText },
  skipReasonHint: {
    ko: "기록으로만 남고 다음 확률 추정에는 쓰이지 않아요." as UiText,
  },
  watchNearThreshold: { ko: "기준선 근접 — 주의 먼저 확인" as UiText },
  watchNeutral: { ko: "상시 관찰 중" as UiText },
  watchStandby: { ko: "장 마감 대기" as UiText },
  watchActive: { ko: "조건 충족 점검" as UiText },
  watchHoldingOrigin: { ko: "보유 종목" as UiText },
  watchCandidateOrigin: { ko: "관심 종목" as UiText },
  counterFirstTitle: { ko: "성급한 매매 전 먼저 확인할 점" as UiText },
  gaugeLabel: { ko: "과거 유사 구간 달성 비율 (최대 70% 눈금)" as UiText },
  capNotice: { ko: "과신 방지를 위해 70% 상한으로 표시해요" as UiText },
  baseDeltaLabel: { ko: "이 조건의 기본 확률 대비 차이(%p)" as UiText },
  naturalFreqPrefix: { ko: "유사한 상황 100번 중 약" as UiText },
  naturalFreqSuffix: { ko: "번 달성" as UiText },
  sampleCold: { ko: "초기 참고치 (판정 30건 미만)" as UiText },
  sampleWarming: { ko: "표본 축적 중 (30~99건)" as UiText },
  sampleMature: { ko: "충분한 과거 표본 (100건 이상)" as UiText },
  stopMarginLabel: { ko: "추적 손절선 여유폭(%)" as UiText },
  shortfallLabel: { ko: "남은 기준 거리(%)" as UiText },
  percentSuffix: { ko: "%" as UiText },
  heldNearHeadline: { ko: "추적 손절선에 가까워졌어요" as UiText },
  heldStandbyHeadline: {
    ko: "장 마감 대기 · 직전 종가로 손절선 여유를 확인했어요" as UiText,
  },
  heldActiveHeadline: { ko: "추적 손절선을 하회했어요" as UiText },
  heldNeutralHeadline: { ko: "보유 추세를 유지하고 있어요" as UiText },
  heldNoStopHeadline: {
    ko: "보유 종목의 가격 추이를 상시 확인하고 있어요" as UiText,
  },
  heldNearCounter: {
    ko: "손절선에 가까워졌지만 아직 이탈 전이에요. 장중 일시 흔들림에 성급히 매도하면 반등 구간을 놓칠 수 있어요." as UiText,
  },
  heldStandbyCounter: {
    ko: "장이 열리면 실시간 체결가로 손절선 이탈 여부를 다시 확인해요." as UiText,
  },
  heldActiveCounter: {
    ko: "일시적 급락 뒤 되돌림 가능성도 함께 점검해 주세요." as UiText,
  },
  heldNeutralCounter: {
    ko: "변동성이 커지면 손절선 간격이 빠르게 줄어들 수 있어요." as UiText,
  },
  heldNoStopCounter: {
    ko: "일봉 이력이 충분히 모이면 변동성 기반 추적 손절선을 함께 보여 드려요." as UiText,
  },
  buyMetPrefix: { ko: "매수 기준 6개 중" as UiText },
  buyMetSuffix: { ko: "개 충족" as UiText },
  unheldNearCounter: {
    ko: "아직 매수 신호가 아니에요. 돌파 직전 추격 매수는 거래량 급증 뒤 단기 되돌림 위험이 커요." as UiText,
  },
  unheldStandbyCounter: {
    ko: "장이 열리면 시초가 갭과 거래량을 반영해 다시 판정해요." as UiText,
  },
  unheldActiveCounter: {
    ko: "돌파 직후 시장 전반이 조정받으면 추세가 무효가 될 수 있어요." as UiText,
  },
  unheldNeutralCounter: {
    ko: "나머지 추세·수급 조건이 갖춰질 때까지 기다리는 구간이에요." as UiText,
  },
} as const;

export type SignalMessageKey = keyof typeof catalog;

export const signalText = (key: SignalMessageKey, locale: Locale): UiText =>
  catalog[key][locale];
