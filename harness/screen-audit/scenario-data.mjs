import { fx } from "./fixtures.mjs";

const signed = (amount, rate, direction) => ({
  amount: fx.krw(amount),
  rate: fx.pct(rate),
  direction,
});

export const portfolio = () => ({
  recordedAt: fx.at("2026-11-25T09:30:00+09:00"),
  connection: "live",
  totalApproximate: fx.krw("3250000"),
  exchangeRate: { kind: "mid-rate", at: fx.at("2026-11-25T09:00:00+09:00") },
  currencies: [
    {
      currency: "KRW",
      holdings: fx.krw("3250000"),
      buyingPower: fx.krw("0"),
      profit: {
        state: "ready",
        profit: signed("-70000", "-2.11", "down"),
        purchase: fx.krw("3320000"),
        basis: "exact",
      },
    },
    {
      currency: "USD",
      holdings: fx.usd("0"),
      buyingPower: fx.usd("0"),
      profit: { state: "empty" },
    },
  ],
  holdings: [
    {
      id: fx.id("005930"),
      name: fx.free("예시전자"),
      ticker: fx.ticker("005930"),
      quantity: fx.qty("12"),
      value: fx.krw("850000"),
      profit: signed("50000", "6.25", "up"),
    },
    {
      id: fx.id("207940"),
      name: fx.free("예시바이오"),
      ticker: fx.ticker("207940"),
      quantity: fx.qty("3"),
      value: fx.krw("2400000"),
      profit: signed("-120000", "-4.76", "down"),
    },
  ],
  today: signed("-15000", "-0.46", "down"),
  unrealized: {
    state: "ready",
    profit: signed("-70000", "-2.11", "down"),
    purchase: fx.krw("3320000"),
    basis: "exact",
  },
  holdingsWithoutCost: fx.dec("1"),
});

const usdHeld = (profit) => ({
  currency: "USD",
  holdings: fx.usd("1820.50"),
  buyingPower: fx.usd("312.40"),
  profit,
});

const usdProfit = {
  state: "ready",
  profit: {
    amount: fx.usd("-184.25"),
    rate: fx.pct("-9.19"),
    direction: "down",
  },
  purchase: fx.usd("2004.75"),
  basis: "exact",
};

export const portfolioUnrealized = (gap) => {
  const ready = portfolio();
  const [krw] = ready.currencies;
  const usdConversion = {
    krwPerUsd: fx.krw("1385"),
    holdingsKrw: fx.krw("2521392"),
    buyingPowerKrw: fx.krw("432674"),
    profitKrw: signed("-255186", "-9.19", "down"),
  };
  if (gap === "missing-fx")
    return {
      ...ready,
      exchangeRate: undefined,
      currencies: [krw, usdHeld(usdProfit)],
      unrealized: { state: "missing-fx" },
    };
  if (gap === "missing-price")
    return {
      ...ready,
      usdConversion,
      currencies: [
        { ...krw, profit: { state: "missing-price" } },
        usdHeld(usdProfit),
      ],
      unrealized: { state: "missing-price" },
    };
  return {
    ...ready,
    totalApproximate: fx.krw("5771392"),
    usdConversion,
    currencies: [krw, usdHeld(usdProfit)],
    unrealized: {
      state: "ready",
      profit: signed("-325186", "-5.40", "down"),
      purchase: fx.krw("6016579"),
      basis: "approximate",
    },
  };
};

export const allocation = () => ({
  instruments: [
    {
      id: fx.id("a-1"),
      label: fx.free("예시바이오"),
      value: fx.krw("2400000"),
      weight: fx.pct("73.8"),
      level: "over-cap",
    },
    {
      id: fx.id("a-2"),
      label: fx.free("예시전자"),
      value: fx.krw("850000"),
      weight: fx.pct("26.2"),
      level: "normal",
    },
  ],
  sectors: [
    {
      id: fx.id("s-1"),
      label: fx.free("헬스케어"),
      value: fx.krw("2400000"),
      weight: fx.pct("73.8"),
      level: "warning",
    },
  ],
  concentration: "concentrated",
});

export const instruments = () => ({
  rows: [
    {
      id: fx.id("i-1"),
      name: fx.free("예시전자"),
      ticker: fx.ticker("005930"),
      origin: "holding",
      todayRate: fx.pct("1.25"),
      direction: "up",
    },
    {
      id: fx.id("i-2"),
      name: fx.free("예시바이오"),
      ticker: fx.ticker("207940"),
      origin: "holding",
      todayRate: fx.pct("-0.50"),
      direction: "down",
    },
  ],
});

export const instrumentDetail = () => ({
  id: fx.id("i-1"),
  name: fx.free("예시전자"),
  ticker: fx.ticker("005930"),
  price: fx.krw("71200"),
  todayRate: fx.pct("1.25"),
  direction: "up",
  quotedAt: fx.at("2026-11-25T10:00:00+09:00"),
  candles: [
    ["c-1", "11-21", "69000", "70100", "68800", "69900"],
    ["c-2", "11-24", "70000", "71500", "69800", "70300"],
    ["c-3", "11-25", "70300", "71400", "70100", "71200"],
  ].map(([id, label, open, high, low, close]) => ({
    id: fx.id(id),
    label: fx.free(label),
    open: fx.dec(open),
    high: fx.dec(high),
    low: fx.dec(low),
    close: fx.dec(close),
  })),
  holding: {
    quantity: fx.qty("12"),
    value: fx.krw("854400"),
    profit: fx.krw("54400"),
    profitRate: fx.pct("6.80"),
  },
});

export const thesis = () => ({
  claims: [
    {
      id: fx.id("cl-1"),
      text: fx.free("메모리 가격 반등"),
      status: "confirmed",
    },
    {
      id: fx.id("cl-2"),
      text: fx.free("웹에서 본 수주 소식"),
      status: "needs-review",
    },
  ],
  history: [
    {
      id: fx.id("h-1"),
      at: fx.at("2026-11-24T20:00:00+09:00"),
      summary: fx.free("수주 주장 추가"),
    },
  ],
});

const card = (overrides) => ({
  id: fx.id("card-1"),
  name: fx.free("예시전자"),
  ticker: fx.ticker("005930"),
  direction: "buy",
  market: "open",
  orderSwitch: "on",
  proposal: fx.id("proposal-1"),
  price: fx.krw("71200"),
  sizing: {
    kind: "sized",
    quantity: fx.qty("3"),
    amount: fx.krw("213600"),
    costs: fx.krw("320"),
    weightAfter: fx.pct("4.2"),
  },
  aiProbability: fx.pct("46"),
  trackedProbability: fx.pct("41"),
  threshold: fx.pct("38"),
  binHitRate: fx.pct("44"),
  binCount: fx.dec("12"),
  rationale: fx.free("3분기 메모리 가격이 올라 영업이익이 늘 가능성이 커요."),
  counterargument: fx.free("원화 강세가 이어지면 수출 이익이 줄 수 있어요."),
  sources: [
    { id: fx.id("s-1"), kind: "tool", label: fx.free("시세 조회") },
    { id: fx.id("s-2"), kind: "news", label: fx.free("예시 뉴스 기사") },
  ],
  ...overrides,
});

export const signals = () => ({
  cards: [
    card({}),
    card({
      id: fx.id("card-2"),
      name: fx.free("예시바이오"),
      ticker: fx.ticker("207940"),
      rationale: fx.free(
        "임상 결과 발표가 늦어져 다음 분기 기술료 수익의 불확실성이 커졌어요.",
      ),
      counterargument: fx.free(
        "새 기술이전 계약을 체결하면 실적 전망이 달라질 수 있어요.",
      ),
      direction: "sell",
      proposal: fx.id("proposal-2"),
      price: fx.krw("800000"),
      sizing: {
        kind: "sized",
        quantity: fx.qty("1"),
        amount: fx.krw("800000"),
        costs: fx.krw("1200"),
        weightAfter: fx.pct("12.5"),
      },
    }),
  ],
});

const combination = (id, model, verdict, judged) => ({
  id: fx.id(id),
  model: fx.free(model),
  horizon: fx.free("며칠"),
  judged: fx.dec(judged),
  verdict,
  brier: verdict === "ready" ? fx.dec("0.214") : undefined,
  bins: [
    ["b1", "30~40", "35", "33", "12"],
    ["b2", "40~50", "45", "47", "21"],
  ].map(([bin, label, mean, hit, count]) => ({
    id: fx.id(`${id}-${bin}`),
    label: fx.free(label),
    meanPrediction: fx.dec(mean),
    hitRate: fx.dec(hit),
    count: fx.dec(count),
  })),
  signalReturn: verdict === "ready" ? fx.pct("3.4") : undefined,
  benchmarkReturn: verdict === "ready" ? fx.pct("1.2") : undefined,
  intervalLow: verdict === "ready" ? fx.pct("-0.8") : undefined,
  intervalHigh: verdict === "ready" ? fx.pct("7.1") : undefined,
  comparisons: fx.dec("3"),
});

export const scorecard = () => ({
  combinations: [
    combination("c-1", "Opus", "ready", "42"),
    combination("c-2", "Sonnet", "pending", "12"),
  ],
});

export const orders = () => ({
  recordedAt: fx.at("2026-11-25T10:15:00+09:00"),
  refresh: "complete",
  rows: [
    {
      id: fx.id("ord-20261125-001"),
      orderedAt: fx.at("2026-11-25T09:30:00+09:00"),
      symbol: fx.ticker("005930"),
      name: fx.free("예시전자"),
      side: "buy",
      quantity: fx.qty("3"),
      filledQuantity: fx.qty("3"),
      price: fx.krw("71200"),
      filledAmount: fx.krw("213600"),
      status: "filled",
      progress: "filled",
      filledAt: fx.at("2026-11-25T09:30:12+09:00"),
    },
    {
      id: fx.id("ord-20261125-002"),
      orderedAt: fx.at("2026-11-25T10:10:00+09:00"),
      symbol: fx.ticker("207940"),
      name: fx.free("예시바이오"),
      side: "sell",
      quantity: fx.qty("1"),
      filledQuantity: fx.qty("0"),
      price: fx.krw("800000"),
      filledAmount: undefined,
      status: "pending",
      progress: "unfilled",
      filledAt: undefined,
    },
  ],
});

export const transactions = () => ({
  recordedAt: fx.at("2026-11-25T09:00:00+09:00"),
  rows: [
    {
      id: fx.id("tx-1"),
      settledAt: fx.at("2026-11-20T00:00:00+09:00"),
      name: fx.free("예시전자"),
      kind: "buy",
      quantity: fx.qty("5"),
      amount: fx.krw("350000"),
      presence: "present",
    },
    {
      id: fx.id("tx-2"),
      settledAt: fx.at("2026-11-21T00:00:00+09:00"),
      name: fx.free("예시배당주"),
      kind: "dividend",
      quantity: undefined,
      amount: fx.krw("12000"),
      presence: "vanished",
    },
  ],
});

export const status = (aiRuntime, aiLimit) => ({
  records: [
    {
      id: fx.id("r-1"),
      at: fx.at("2026-11-25T08:00:00+09:00"),
      check: fx.free("AI 실행 환경"),
      detail: fx.free("격리 설정 확인에 실패했어요"),
    },
  ],
  aiRuntime,
  aiLimit,
  sources: [
    {
      id: fx.id("src-1"),
      name: fx.free("연합뉴스"),
      lastSuccess: fx.at("2026-11-25T09:10:00+09:00"),
    },
    { id: fx.id("src-2"), name: fx.free("SEC EDGAR"), lastSuccess: undefined },
  ],
  aiUsage: [
    {
      id: fx.id("u-1"),
      task: fx.free("확률 추정"),
      tokens: fx.dec("12345"),
      seconds: fx.dec("42"),
    },
  ],
  parseDrops: [],
  orderReconciliation: {
    status: "consistent",
    checkedAt: fx.at("2026-11-25T10:15:00+09:00"),
    issues: [],
  },
});

export const researchStress = () => ({
  holdings: {
    status: "ready",
    notices: ["partialAccountSync", "aiSummaryWithheld"],
    asOf: "2026-12-09T09:30:00+09:00",
    layerCards: [
      {
        status: "disclosureReview",
        heldCount: 6,
        factors: [],
        metrics: [
          "삼성바이오로직스우선주: 최근 7일 주요 공시 2건 확인 필요",
          "한국전력기술주식회사: 단일 종목 비중 상한 근접 점검",
        ],
      },
    ],
    entries: [
      {
        symbol: "052690",
        displayName: "한국전력기술주식회사",
        detail: "available",
        body: "보유 종목 공시와 재무 변동을 함께 확인했습니다 [1].",
      },
    ],
    sources: [
      {
        title: "한국전력기술주식회사 분기보고서",
        url: "https://example.org/holdings-report",
        observedAt: "2026-12-09T09:10:00+09:00",
      },
    ],
  },
  candidates: {
    status: "ready",
    notices: ["krWarningsUnread", "usWarningsUnread"],
    asOf: "2026-12-09T09:30:00+09:00",
    layerCards: [
      {
        status: "macroHeadwind",
        heldCount: 6,
        factors: [
          {
            kind: "longRate",
            latest: "4.48",
            zScore: "+1.35",
            asOf: "2026-12-08",
          },
          {
            kind: "usdKrw",
            latest: "1,428.5",
            zScore: "+1.82",
            asOf: "2026-12-08",
          },
        ],
        metrics: ["거시 역풍 구간에서는 현금흐름과 부채비율을 우선 점검해요"],
      },
    ],
    comparisonRows: [
      {
        symbol: "207945",
        displayName: "삼성바이오로직스우선주",
        market: "kr",
        role: "candidate",
        detail: "available",
        data: "scored",
        scores: {
          totalScore: "88.6",
          percentileRank: "96",
          qualityScore: "92",
          valueScore: "79",
          growthScore: "90",
          momentumScore: "86",
          tier: "priorityReview",
          grade: "strongRecommend",
          vsWeakestHolding: "+18.6",
          swapHint: "considerSwap",
          caution: "earningsIllusion",
          fiscalYear: "2025",
        },
      },
      {
        symbol: "BRK.B",
        displayName: "Berkshire Hathaway Inc. Class B",
        market: "us",
        role: "candidate",
        detail: "available",
        data: "scored",
        scores: {
          totalScore: "84.2",
          percentileRank: "91",
          qualityScore: "94",
          valueScore: "76",
          growthScore: "74",
          momentumScore: "82",
          tier: "priorityReview",
          grade: "positiveReview",
          vsWeakestHolding: "+15.4",
          swapHint: "considerSwap",
          caution: "shortTermOverheated",
          fiscalYear: "2025",
        },
      },
      {
        symbol: "052690",
        displayName: "한국전력기술주식회사",
        market: "kr",
        role: "held",
        detail: "available",
        data: "scored",
        scores: {
          totalScore: "61.4",
          percentileRank: "48",
          qualityScore: "64",
          valueScore: "58",
          growthScore: "62",
          momentumScore: "59",
          tier: "cautionNeeded",
          grade: "cautiousHold",
          vsWeakestHolding: null,
          swapHint: "none",
          caution: "highCreditOrShort",
          fiscalYear: "2025",
        },
      },
      {
        symbol: "005935",
        displayName: "삼성전자우선주",
        market: "kr",
        role: "held",
        detail: "available",
        data: "scored",
        scores: {
          totalScore: "42.8",
          percentileRank: "19",
          qualityScore: "40",
          valueScore: "55",
          growthScore: "38",
          momentumScore: "41",
          tier: "cautionNeeded",
          grade: "avoid",
          vsWeakestHolding: null,
          swapHint: "none",
          caution: "financialDistress",
          fiscalYear: "2025",
        },
      },
      {
        symbol: "459580",
        displayName: "KODEX CD금리액티브(합성)상장지수투자신탁",
        market: "kr",
        role: "candidate",
        detail: "available",
        data: "noFinancials",
        scores: null,
      },
      {
        symbol: "000660",
        displayName: "에스케이하이닉스주식회사",
        market: "kr",
        role: "candidate",
        detail: "available",
        data: "keyMissing",
        scores: null,
      },
      {
        symbol: "NVDA",
        displayName: "NVIDIA Corporation Common Stock",
        market: "us",
        role: "candidate",
        detail: "available",
        data: "secContactMissing",
        scores: null,
      },
      {
        symbol: "480040",
        displayName: "한국첨단반도체소재장비홀딩스",
        market: "kr",
        role: "candidate",
        detail: "unavailable",
        data: "shortHistory",
        scores: null,
      },
      {
        symbol: "MSFT",
        displayName: "Microsoft Corporation Common Stock",
        market: "us",
        role: "candidate",
        detail: "available",
        data: "deferred",
        scores: null,
      },
      {
        symbol: "035420",
        displayName: "네이버클라우드플랫폼지주",
        market: "kr",
        role: "candidate",
        detail: "unavailable",
        data: "fetchFailed",
        scores: null,
      },
    ],
    entries: [
      {
        symbol: "207945",
        displayName: "삼성바이오로직스우선주",
        detail: "available",
        body: "연결 재무와 수주 잔고를 기준으로 상위권 점수를 확인했습니다 [1].",
      },
    ],
    sources: [
      {
        title: "OpenDART 2025 사업보고서 및 정량 비교표",
        url: "https://example.org/candidates-stress",
        observedAt: "2026-12-09T09:20:00+09:00",
      },
    ],
  },
  economy: {
    status: "ready",
    notices: [],
    asOf: "2026-12-09T09:30:00+09:00",
    layerCards: [
      {
        status: "macroHeadwind",
        heldCount: 6,
        factors: [
          {
            kind: "oilPrice",
            latest: "81.4",
            zScore: "+0.94",
            asOf: "2026-12-08",
          },
          {
            kind: "volatility",
            latest: "22.6",
            zScore: "+1.41",
            asOf: "2026-12-08",
          },
        ],
        metrics: [],
      },
    ],
    entries: [
      {
        symbol: null,
        displayName: null,
        detail: "unavailable",
        body: "장기 금리와 원/달러 환율 변동성이 커져 업종별 원가 부담을 점검했습니다 [1].",
      },
    ],
    sources: [
      {
        title: "거시 지표 종합 점검",
        url: "https://example.org/economy-stress",
        observedAt: "2026-12-09T09:05:00+09:00",
      },
    ],
  },
});

export const statusStress = () => ({
  checkedAt: fx.at("2026-12-09T09:30:00+09:00"),
  records: [
    {
      id: fx.id("rec-1"),
      at: fx.at("2026-12-09T09:28:00+09:00"),
      check: fx.free("토스 주문 대조"),
      detail: fx.free(
        "앱 주문 기록과 토스 주문 내역에 차이가 있어 실제 체결 상태를 토스증권 앱에서 확인해야 해요.",
      ),
    },
    {
      id: fx.id("rec-2"),
      at: fx.at("2026-12-09T09:20:00+09:00"),
      check: fx.free("AI 실행 환경"),
      detail: fx.free(
        "허용된 도구 설정이 안전 기준과 달라 해당 실행 환경의 자동 작업을 잠시 멈췄어요.",
      ),
    },
    {
      id: fx.id("rec-3"),
      at: fx.at("2026-12-09T09:12:00+09:00"),
      check: fx.free("Gemini 모델"),
      detail: fx.free("실행 환경을 확인하지 못해 다음 시도에 다시 살펴볼게요."),
    },
    {
      id: fx.id("rec-4"),
      at: fx.at("2026-12-09T08:55:00+09:00"),
      check: fx.free("주문 사전 요건"),
      detail: fx.free(
        "토스증권 앱에서 거래소 설정과 위험 안내 확인이 필요해요.",
      ),
    },
  ],
  aiRuntime: {
    kind: "unavailable",
    reason: fx.free("허용된 도구 설정이 안전 기준과 달라요."),
  },
  aiLimit: {
    kind: "waiting",
    resumesAt: fx.at("2026-12-09T14:30:00+09:00"),
  },
  webModel: { kind: "retrying" },
  sources: [
    {
      id: fx.id("src-dart"),
      name: fx.free("OpenDART 연간 재무"),
      lastSuccess: fx.at("2026-12-09T09:15:00+09:00"),
    },
    {
      id: fx.id("src-sec"),
      name: fx.free("SEC EDGAR"),
      lastSuccess: fx.at("2026-12-09T09:10:00+09:00"),
    },
    {
      id: fx.id("src-kind"),
      name: fx.free("한국거래소 KIND 공시"),
      lastSuccess: undefined,
    },
  ],
  aiUsage: [
    {
      id: fx.id("usage-1"),
      task: fx.free("종목별 확률 추정"),
      tokens: fx.dec("1245678"),
      seconds: fx.dec("312"),
    },
    {
      id: fx.id("usage-2"),
      task: fx.free("심층 연구 및 근거 검증"),
      tokens: fx.dec("842190"),
      seconds: fx.dec("198"),
    },
    {
      id: fx.id("usage-3"),
      task: fx.free("후보 종목 탐색"),
      tokens: fx.dec("412900"),
      seconds: fx.dec("96"),
    },
  ],
  parseDrops: [
    {
      id: fx.id("dart-fundamentals:dart-fundamentals:unmapped-account-label"),
      source: fx.free("OpenDART 연간 재무"),
      stage: fx.free("DART 재무 파싱"),
      reason: fx.free("계정과목 미매핑"),
      detail: fx.free(
        "dart-missing-core-accounts: 연결영업손실·지배기업소유주귀속순이익 계정 매핑 실패 (corp_code=00126380, bsns_year=2025, reprt_code=11011)",
      ),
      droppedCount: fx.dec("14"),
      lastSeenAt: fx.at("2026-12-09T09:24:00+09:00"),
    },
    {
      id: fx.id("sec-edgar:sec-fundamentals:currency-or-period-mismatch"),
      source: fx.free("SEC EDGAR"),
      stage: fx.free("SEC 재무 파싱"),
      reason: fx.free("통화·결산기간 불일치"),
      detail: fx.free(
        "sec-companyfacts-period-mismatch: non-USD currency=EUR 및 365일 미만 단기 회계연도 필터 제외 (cik=0000320193, form=10-K)",
      ),
      droppedCount: fx.dec("7"),
      lastSeenAt: fx.at("2026-12-09T09:21:00+09:00"),
    },
    {
      id: fx.id("toss-broker:market-candles:invalid-row-timestamp"),
      source: fx.free("토스증권"),
      stage: fx.free("시세 캔들 읽기"),
      reason: fx.free("시각 형식 오류"),
      detail: fx.free(
        "candles-history-skipped: malformed_timestamp=3, future_dated=2, non_monotonic_bar=1 (symbol=207945)",
      ),
      droppedCount: fx.dec("6"),
      lastSeenAt: fx.at("2026-12-09T09:18:00+09:00"),
    },
    {
      id: fx.id("toss-broker:order-history:missing-required-field"),
      source: fx.free("토스증권"),
      stage: fx.free("주문 내역 읽기"),
      reason: fx.free("필수 항목 누락"),
      detail: fx.free(
        "open-order-missing-broker-id: 체결 수량 또는 주문 번호 필드가 비어 있어 대조 후보에서 제외 (account=0731)",
      ),
      droppedCount: fx.dec("3"),
      lastSeenAt: fx.at("2026-12-09T09:14:00+09:00"),
    },
    {
      id: fx.id("dart-disclosure-api:disclosures:unlinked-issuer"),
      source: fx.free("OpenDART 공시 API"),
      stage: fx.free("공시 수집·연결"),
      reason: fx.free("발행체 미연결"),
      detail: fx.free(
        "issuer-match-failed: 우선주·지주사 약칭 불일치로 9건 미연결 (rcept_no=20261209000481)",
      ),
      droppedCount: fx.dec("9"),
      lastSeenAt: fx.at("2026-12-09T09:11:00+09:00"),
    },
    {
      id: fx.id(
        "ai-analysis:ai-output-verification:claim-verification-rejected",
      ),
      source: fx.free("AI 분석"),
      stage: fx.free("AI 출력 검증"),
      reason: fx.free("근거·수치 검증 거절"),
      detail: fx.free(
        "dashboard-research-audit-withheld: 인용 수치 불일치 감지 후 직전 검증 본문으로 안전 복구 완료",
      ),
      droppedCount: fx.dec("2"),
      lastSeenAt: fx.at("2026-12-09T09:06:00+09:00"),
    },
  ],
  orderReconciliation: {
    status: "mismatched",
    checkedAt: fx.at("2026-12-09T09:28:00+09:00"),
    issues: [
      {
        id: fx.id("accepted-but-missing:ORD-TOSS-20261209-005930-998877665544"),
        kind: "accepted-but-missing",
        orderId: fx.free("ORD-TOSS-20261209-005930-998877665544332211"),
        detail: fx.free("접수된 주문이 토스 내역에 보이지 않아요."),
      },
      {
        id: fx.id("content-mismatch:ORD-TOSS-20261209-207945-112233445566"),
        kind: "content-mismatch",
        orderId: fx.free("ORD-TOSS-20261209-207945-112233445566778899"),
        detail: fx.free("주문 종목·방향·수량 정보가 서로 달라요."),
      },
      {
        id: fx.id("unknown-without-broker-order:CLI-20261209-BRKB-88776655"),
        kind: "unknown-without-broker-order",
        orderId: fx.free("CLI-20261209-BRKB-887766554433221100"),
        detail: fx.free("결과가 확인되지 않은 주문이 토스 내역에 없어요."),
      },
    ],
  },
});

export const dataStatusStress = () => ({
  checked_at: "2026-12-09T09:30:00+09:00",
  jobs: [
    {
      job: "holdings",
      last_success: "2026-12-09T09:25:00+09:00",
      last_run: { at: "2026-12-09T09:25:00+09:00", outcome: "succeeded" },
      next_run: "2026-12-09T09:35:00+09:00",
    },
    {
      job: "transactions",
      last_success: "2026-12-09T08:40:00+09:00",
      last_run: { at: "2026-12-09T09:15:00+09:00", outcome: "failed" },
      next_run: "2026-12-09T10:00:00+09:00",
    },
    {
      job: "estimates",
      last_success: "2026-12-09T08:20:00+09:00",
      last_run: { at: "2026-12-09T09:10:00+09:00", outcome: "waiting" },
      next_run: "2026-12-09T11:00:00+09:00",
    },
    {
      job: "kr-scoring",
      last_success: "2026-12-08T16:10:00+09:00",
      last_run: { at: "2026-12-09T08:30:00+09:00", outcome: "skipped" },
      next_run: "2026-12-09T16:10:00+09:00",
    },
    {
      job: "us-scoring",
      last_success: null,
      last_run: { at: "2026-12-09T07:05:00+09:00", outcome: "failed" },
      next_run: "2026-12-10T07:00:00+09:00",
    },
    {
      job: "morning-briefing",
      last_success: "2026-12-09T08:20:00+09:00",
      last_run: { at: "2026-12-09T08:20:00+09:00", outcome: "succeeded" },
      next_run: "2026-12-10T08:20:00+09:00",
    },
    {
      job: "pre-us-market-check",
      last_success: "2026-12-08T22:30:00+09:00",
      last_run: null,
      next_run: "2026-12-09T22:30:00+09:00",
    },
    {
      job: "backup",
      last_success: null,
      last_run: null,
      next_run: null,
    },
  ],
});

export const jobActivityStress = () => ({
  jobs: [
    { job: "holdings", activity: "idle", manual_run: "available" },
    { job: "transactions", activity: "running", manual_run: "available" },
    { job: "estimates", activity: "waiting-busy", manual_run: "available" },
    { job: "kr-scoring", activity: "waiting-limit", manual_run: "available" },
    {
      job: "us-scoring",
      activity: "waiting-unavailable",
      manual_run: "available",
    },
    { job: "morning-briefing", activity: "idle", manual_run: "available" },
    { job: "pre-us-market-check", activity: "queued", manual_run: "available" },
    { job: "backup", activity: "idle", manual_run: "unavailable" },
  ],
});

const stressInstruments = [
  "삼성바이오로직스우선주",
  "KODEX 미국S&P500TR(H)합성선물인버스2X",
  "Berkshire Hathaway Inc. Class B",
  "TIGER 미국필라델피아반도체레버리지(합성)",
  "한국전력기술주식회사",
  "JPMorgan Equity Premium Income ETF",
  "에스케이하이닉스주식회사",
  "NVIDIA Corporation Common Stock",
];

const stressKinds = [
  "buy",
  "sell",
  "dividend",
  "deposit",
  "withdrawal",
  "fee",
  "other",
];

export const transactionsStress = () => ({
  recordedAt: fx.at("2026-12-09T09:30:00+09:00"),
  rows: Array.from({ length: 30 }, (_, index) => {
    const kind = stressKinds[index % stressKinds.length];
    const hasQty = kind === "buy" || kind === "sell";
    const isUsd = index % 4 === 2;
    const day = String(30 - Math.floor(index / 2)).padStart(2, "0");
    const hour = String(9 + (index % 7)).padStart(2, "0");
    const minute = String((index * 7) % 60).padStart(2, "0");
    return {
      id: fx.id(`tx-stress-${index + 1}`),
      settledAt: fx.at(`2026-11-${day}T${hour}:${minute}:00+09:00`),
      name: fx.free(stressInstruments[index % stressInstruments.length]),
      kind,
      quantity: hasQty ? fx.qty(String((index + 1) * 3)) : undefined,
      amount: isUsd
        ? fx.usd(String((index % 2 === 0 ? 1 : -1) * (1245.5 + index * 137.25)))
        : fx.krw(
            String((index % 2 === 0 ? 1 : -1) * (485000 + index * 195000)),
          ),
      presence: index % 5 === 1 ? "vanished" : "present",
    };
  }),
});

export const profile = () => ({
  horizon: "few-days",
  riskAppetite: "conservative",
  instrumentCap: "15",
  sectorCap: "30",
  excludedTypes: ["etf"],
});

export const orderSettings = () => ({
  marketOrders: "on",
  hoursHorizon: "off",
  cardExpiry: "15",
  orderCountLimit: "5",
});

export const updateReady = {
  current_version: "0.1.0",
  state: {
    ready: { version: "0.2.0", notes: "- 자동 업데이트를 넣었어요" },
  },
};
