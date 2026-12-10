import type { UiText } from "../../shared/lib";

export const researchText = {
  positions: "보유 내역" as UiText,
  "daily-briefing": "오늘 브리핑" as UiText,
  signals: "신호 보기" as UiText,
  detail: "종목 상세" as UiText,
  asOf: "분석 기준" as UiText,
  openExternal: "원문 열기 ↗" as UiText,
  holdings: "보유 자산 평가" as UiText,
  candidates: "새 종목 후보" as UiText,
  economy: "경제와 산업 동향" as UiText,
  empty: "아직 조사 결과가 없어요." as UiText,
  refreshing: "새 자료를 확인하고 있어요." as UiText,
  holdingsChecking: "보유 평가 확인 중" as UiText,
  candidatesChecking: "후보 확인 중" as UiText,
  economyChecking: "동향 확인 중" as UiText,
  progressPrefix: "재무 보충" as UiText,
  progressSep: "/" as UiText,
  failed: "이번 조사 결과를 불러오지 못했어요." as UiText,
  countUnit: "건" as UiText,
  cited: "인용" as UiText,
  total: "전체" as UiText,
  reason: "이유" as UiText,
  risk: "위험" as UiText,
  condition: "확인 조건" as UiText,
  collapse: "접기" as UiText,
  additional: "추가 자료" as UiText,
  remaining: "더 보기" as UiText,
  showCount: "개" as UiText,
  sources: "근거 자료" as UiText,
  loading: "조사 결과를 불러오고 있어요." as UiText,
  loadFailed:
    "조사 결과를 불러오지 못했어요. 잠시 뒤 자동으로 다시 시도해요." as UiText,
  krWarningsUnread:
    "종목 경고를 확인하지 못해 국내 후보를 이번에 뺐어요." as UiText,
  usWarningsUnread:
    "종목 경고를 확인하지 못해 미국 후보를 이번에 뺐어요." as UiText,
  aiSummaryWithheld:
    "AI 요약이 확인된 수치와 맞지 않아 이번에는 보여 드리지 않아요. 아래 수치와 근거 자료를 직접 확인해 주세요." as UiText,
  partialAccountSync:
    "일부 계좌의 동기화가 끝나지 않아 확인된 보유 내역 기준으로 먼저 계산했어요." as UiText,
  aiSummaryUnavailable:
    "AI 요약을 만들지 못해 확인된 지표와 근거 자료만 먼저 보여 드려요." as UiText,
  aiSummaryUnavailableComparison:
    "AI 요약을 만들지 못해 정량 지표와 비교표만 먼저 보여 드려요." as UiText,
  reasonNoConnectorOrAccount:
    "토스증권 계좌를 연결하면 조사 결과를 보여 드려요." as UiText,
  reasonNoHoldings:
    "현재 보유 중인 종목이 없어 평가할 대상이 없어요." as UiText,
  reasonNoQualifiedCandidates:
    "이번 조사에서 기준을 통과한 새 종목 후보가 없어요." as UiText,
  reasonNotRunYet: "아직 완료된 조사 결과가 없어요." as UiText,
  reasonAccountSyncPending:
    "토스증권 보유 내역을 아직 불러오지 못해 조사하지 못했어요. 계좌 동기화 뒤 자동으로 다시 확인해요." as UiText,
  reasonAccountSyncFailed:
    "토스증권 계좌 동기화에 실패해 조사하지 못했어요. 계좌 동기화 뒤 자동으로 다시 확인해요." as UiText,
  reasonMarketDataUnavailable:
    "시세·업종 데이터를 가져오지 못해 이번 조사를 마치지 못했어요. 잠시 뒤 자동으로 다시 시도해요." as UiText,
  reasonAiUnavailable:
    "AI를 쓸 수 없어 이번 조사 요약을 만들지 못했어요." as UiText,
  reasonTimedOut:
    "조사 시간이 초과되어 결과를 끝까지 만들지 못했어요. 다음 갱신 때 다시 시도해요." as UiText,
  reasonStorageUnavailable:
    "앱에서 조사 데이터를 읽는 중 문제가 생겼어요. 잠시 뒤 다시 불러와요." as UiText,
  comparisonCaption: "새 후보 정량 비교 (100점 만점)" as UiText,
  heldComparisonCaption:
    "보유 종목 정량 비교 (비교 기준 · 100점 만점)" as UiText,
  colInstrument: "종목" as UiText,
  colTotal: "종합" as UiText,
  colQuality: "기업 체력" as UiText,
  colValue: "가격 매력" as UiText,
  colGrowth: "성장 흐름" as UiText,
  colMomentum: "추세·수급" as UiText,
  colReview: "판정" as UiText,
  marketAll: "전체" as UiText,
  marketKr: "국내" as UiText,
  marketUs: "미국" as UiText,
  marketFilterLabel: "시장별 비교 보기" as UiText,
  filteredMarketEmpty: "선택한 시장에 비교할 종목이 아직 없어요." as UiText,
  focusHeading: "주목할 새 후보" as UiText,
  focusEmptyVerdict:
    "이번 조사에서 적극 추천할 새 후보가 없어요. 아래 비교표에서 관찰 대상만 확인하세요." as UiText,
  focusUnscoredVerdict:
    "아직 채점이 끝난 새 후보가 없어요. 아래 비교표에서 데이터 상태를 확인하세요." as UiText,
  focusTotalPrefix: "종합" as UiText,
  focusTotalSuffix: "점" as UiText,
  focusCautionPrefix: "주의:" as UiText,
  focusSummaryToggle: "AI 요약 보기" as UiText,
  heldBaselineToggle: "보유 종목과 비교 보기" as UiText,
  heldOnlyNotice:
    "선택한 시장에 새 후보가 없어요. 보유 종목 기준선만 보여 드려요." as UiText,
  stockCountUnit: "종목" as UiText,
  metaSeparator: "·" as UiText,
  additionalAnalysisToggle: "종목별 AI 분석 보기" as UiText,
  fiscalFootnotePrefix: "재무 지표는 최근 연간 사업보고서(" as UiText,
  fiscalFootnoteSuffix: "년) 기준" as UiText,
  fiscalFootnoteGeneric: "재무 지표는 최근 연간 사업보고서 기준" as UiText,
  gradeStrongRecommend: "우선 추천" as UiText,
  gradePositiveReview: "긍정 검토" as UiText,
  gradeNeutralWatch: "중립 관찰" as UiText,
  gradeCautiousHold: "신중 관망" as UiText,
  gradeAvoid: "비추천" as UiText,
  vsWeakestShortSuffix: "점 우위" as UiText,
  swapHintBadge: "교체 검토" as UiText,
  layerDetailsToggle: "반대 시나리오 · 다시 볼 조건" as UiText,
  counterScenarioLabel: "반대 시나리오" as UiText,
  revisitTriggerLabel: "다시 볼 조건" as UiText,
  macroTailwindBadge: "거시 우호" as UiText,
  macroNeutralBadge: "거시 중립" as UiText,
  macroHeadwindBadge: "거시 역풍" as UiText,
  macroKeyMissingBadge: "거시 자료 없음" as UiText,
  macroUnavailableBadge: "거시 자료 확인 실패" as UiText,
  disclosureReviewBadge: "공시 점검" as UiText,
  noDisclosureBadge: "특이 공시 없음" as UiText,
  macroTailwindHeadline:
    "금리·환율·유가·변동성 흐름이 보유 종목에 우호적이에요" as UiText,
  macroNeutralHeadline:
    "금리·환율·유가·변동성 흐름이 보유 종목에 뚜렷한 방향을 주지 않아요" as UiText,
  macroHeadwindHeadline:
    "금리·환율·유가·변동성 흐름이 보유 종목에 부담이에요" as UiText,
  macroKeyMissingHeadline:
    "FRED 키가 없어 거시 지표를 가져오지 못했어요. 설정에서 FRED 키를 넣으면 보여 드려요." as UiText,
  macroUnavailableHeadline:
    "이번에 거시 지표를 가져오지 못했어요. 중립으로 보지 말고 다음 갱신을 기다려 주세요." as UiText,
  disclosureReviewHeadline:
    "최근 주요 공시가 있어 보유 종목 점검이 필요해요" as UiText,
  noDisclosureHeadline: "보유 종목에 최근 주요 공시가 없어요" as UiText,
  heldCountPrefix: "보유" as UiText,
  heldCountSuffix: "종목 기준" as UiText,
  macroCounter:
    "단기 지표 변화만으로 추세 전환을 단정하기보다 금리와 환율 흐름이 함께 이어지는지 확인해야 해요." as UiText,
  macroRevisit:
    "장기 금리나 원/달러 환율의 1년 대비 z점수가 ±1을 넘나들면 다시 점검해요." as UiText,
  holdingsCounter:
    "호재성 기사가 이미 단기 급등과 거래량 급증으로 주가에 선반영된 경우 추격 매수는 불리할 수 있어요." as UiText,
  holdingsRevisit:
    "단일 종목 비중이 상한선에 근접하거나 자금조달·전환사채 공시가 접수되면 즉시 재평가해요." as UiText,
  factorLongRate: "미 국채 10년 금리(%)" as UiText,
  factorUsdKrw: "원/달러 환율(원)" as UiText,
  factorOilPrice: "WTI 유가(달러)" as UiText,
  factorVolatility: "VIX 변동성 지수" as UiText,
  factorZScoreLabel: "1년 대비 z점수" as UiText,
  factorAsOfLabel: "기준일" as UiText,
  noData: "데이터 없음" as UiText,
  scoreEmpty: "—" as UiText,
  dataKeyMissing: "DART 키가 없어 재무를 읽지 못했어요" as UiText,
  dataSecContactMissing:
    "설정 > 뉴스·데이터에 SEC 연락처를 넣으면 미국 재무를 채점해요" as UiText,
  dataNoFinancials: "공시된 연간 재무가 없어요" as UiText,
  dataFinancialFormat:
    "금융사 재무제표 양식이라 아직 점수를 내지 못해요" as UiText,
  dataUnreadableStatements: "재무제표에서 핵심 항목을 읽지 못했어요" as UiText,
  dataNoShareCount: "공시된 발행 주식 수가 없어요" as UiText,
  dataNotCommonShare: "보통주가 아니라 점수 비교 대상이 아니에요" as UiText,
  dataNotCollected: "미국 종목 재무는 아직 모으지 않아요" as UiText,
  dataShortHistory: "일봉 이력이 부족해요" as UiText,
  dataFetchFailed: "재무·시세 조회에 실패했어요" as UiText,
  dataDeferred: "다음 갱신 때 자동으로 채워요" as UiText,
  cautionInsufficientData: "거래 이력 부족" as UiText,
  cautionMarketWarning: "시장 경보·거래정지" as UiText,
  cautionLowLiquidity: "유동성 부족" as UiText,
  cautionFinancialDistress: "재무 건전성 주의" as UiText,
  cautionCreditOverheat: "신용·공매도 과열" as UiText,
  cautionExcessiveDilution: "주식 수 급증 희석" as UiText,
  cautionEarningsIllusion: "현금흐름 대비 착시 이익" as UiText,
  cautionWeakQuality: "수익 체력 약세" as UiText,
  cautionOperatingCashLoss: "영업·현금 적자" as UiText,
  cautionOvervalued: "밸류 부담" as UiText,
  cautionShortTermOverheated: "단기 급등 과열" as UiText,
  cautionHighCreditOrShort: "신용·대차 비중 높음" as UiText,
  cautionDilutionWarning: "지분 희석 주의" as UiText,
  cautionBrokenTrend: "중기 추세 하회" as UiText,
} as const;
