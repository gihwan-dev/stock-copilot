# R-17: 한·미 거시·산업·기업 재무 데이터 수집 확장과 결정론적 정규화

- 확인일: 2026-12-06
- 목적: 단일 시점 스냅샷·ETF 근사치·미시 테마 잡음 업종으로 인해 대시보드 리서치가 방향성을 판정하지 못하는 구조적 병목을 해소하고, 유료 단말기 없이 한국·미국 재무제표와 거시 시계열을 Rust 코어에서 결정론적으로 정규화한다.

## 1. 요약

1. 거시 지표는 한·미 금리·물가·환율·유동성·한국 수출/반도체 사이클·신용/변동성·원자재를 11개 핵심 군으로 압축하고, 동질 시계열 다기간 변화량과 역사적 백분위·강건 Z-score, 전 평면 무중첩 장단기 커브 국면을 Rust가 사전 산출한다.
2. 단순함 원칙(P-1·P-5)을 지키기 위해 무인증 기본 경로(토스 시장지표 일봉 + 토스 단건 환율 일별 로컬 누적 + 국내 달러선물 ETF 일봉 + 미 재무부 금리 XML + SEC EDGAR XBRL)만으로 전체 파이프라인이 동작하며, 선택 키는 기존 OpenDART·FRED 외에 한국은행 ECOS 1종(`DataSource::BokEcos`)만 추가한다.
3. 토스 세분화 업종은 4중 잡음 제거 게이트 통과분만 11대 섹터·25대 산업군으로 재집계하고, 한국 수출주 원화 약세 수혜와 미국 보유분 원화 환산 쿠션을 분리해 포트폴리오 거시 적합도(`PortfolioMacroFit`)를 산출한다.
4. 한국 OpenDART(`fnlttSinglAcntAll` + `stockTotqySttus`)와 미국 SEC EDGAR(`api/xbrl/companyfacts`)는 9대 표준 지표 폴백 체인과 기간 일수 기반 분류로 Q4 단독 및 하이브리드 허용오차 검증 TTM 수치를 역산한다.
5. 유료 컨센서스 부재는 시총 정규화 무차원 증감 기반 예상외이익(`SUE_mcap`, `SUE_vol`) + 매출·영업이익 가속도 + 거래소 캘린더 정규장 마감시각 정렬 초과수익률(`CAR[-1,+1]`) 3축으로 대체한다.

## 2. 핵심 거시 시계열 명세 및 수집·보안 방어 규칙

- **한국은행 ECOS 키 보안 규칙(`SEC-1`)**: ECOS API는 요청 URL 경로 세그먼트(`https://ecos.bok.or.kr/api/StatisticSearch/{API_KEY}/json/kr/...`)에 인증키가 삽입되므로, `SourceRegistry`에 별도 `HttpDataSource::BokEcos`(`allowed_hosts: &["ecos.bok.or.kr"]`)를 등록하고 모든 HTTP 에러·트레이싱·진단 출력에서 `/StatisticSearch/<REDACTED>/` 경로 마스킹을 강제한다.

| #   | 지표군           | 기본 무인증 경로                                                                                             | 선택 키 보강 경로 (ECOS / FRED)                               | 주기 및 비교 창                    | 수집·파싱 방어 규칙                                                                                                                                                                                                                                       |
| --- | ---------------- | ------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------- | ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | 한국 정책금리    | 한은 보도자료 RSS                                                                                            | ECOS `722Y001` / `0101000` (D)                                | D · `1M/3M/1Y` `bp`                | 휴일 행 부재 시 직전 유효값(LOCF)                                                                                                                                                                                                                         |
| 2   | 한국 국고채·커브 | 토스 시장지표 일봉(`KrBond3Y`, `KrBond10Y`)                                                                  | ECOS `817Y002` (`01020000` 3년, `01021000` 10년)              | D · `1D/1W/1M/3M/1Y` `bp`          | `10Y-3Y` 스프레드는 7일 창 내 최근 공통 관측일만 차감                                                                                                                                                                                                     |
| 3   | 한국 물가        | - (키 없으면 생략)                                                                                           | ECOS `901Y009` 총지수(`0`), `901Y010` 근원(`QB`)              | M · `MoM`, `3M 연율화`, `YoY`      | 2026-12-18 기준년 개편(`2020=100` → `2025=100`): `UNIT_NAME` 변경 감지 시 전 기간 재적재                                                                                                                                                                  |
| 4   | 한국 유동성(M2)  | - (키 없으면 생략)                                                                                           | ECOS `161Y005` 조정계열(`BBHS00`), `161Y006` 원계열(`BBHA00`) | M · `MoM(조정계열)`, `YoY(원계열)` | 종료된 구 계열 `101Y004`(`INFO-200`) 사용 금지                                                                                                                                                                                                            |
| 5   | 원/달러·달러지수 | 토스 현재 환율(`exchange-rate`) 일별 SQLite 누적 또는 국내 미국달러선물 ETF 일봉(`candles`, `ProxyEtf` 표지) | ECOS `731Y001`/`0000001`(D 전용) + FRED `DEXKOUS`·`DTWEXBGS`  | D · `1D/1W/1M/3M/1Y` `%`           | **이종 원시 가격 접합 금지**: 비교 창 `[t-k, t]` 양 끝점이 모두 SQLite 현물 누적치에 존재(`count >= k+1`)할 때만 현물로 변화율을 계산하고, 부족한 창은 `[t-k, t]` 양 끝점 모두 달러선물 ETF 일봉 단일 시계열로 동질 계산; `731Y001`에 월별(`M`) 요청 금지 |
| 6   | 한국 수출·반도체 | 반도체 섹터 시총가중 지수·공시                                                                               | ECOS `403Y001` 수출물량·금액지수                              | M · `3개월 이동합 YoY`             | 설·추석 조업일수 왜곡 방지를 위해 `3MMA YoY` 병행                                                                                                                                                                                                         |
| 7   | 미국 정책금리    | 연준 보도자료 RSS                                                                                            | FRED `DFEDTARU`, `DFEDTARL`, `DFF`                            | D · `1M/3M/1Y` `bp`                | 한·미 정책금리 역전폭(`BOK - Fed Mid`) 공통일 산출                                                                                                                                                                                                        |
| 8   | 미국 국채·커브   | 미 재무부 일별 XML(`UST_2Y`, `UST_10Y`)                                                                      | FRED `DGS2`, `DGS10`, `T10Y2Y`                                | D · `1D/1W/1M/3M/1Y` `bp`          | FRED 결측 문자열 `"."` 파싱 가드 필수                                                                                                                                                                                                                     |
| 9   | 미국 물가        | - (키 없으면 생략)                                                                                           | FRED `CPIAUCSL`, `CPILFESL`, `PCEPILFE`                       | M · `MoM`, `3M 연율화`, `YoY`      | 과거치 소급 개정 대응 직전 24개월 덮어쓰기(upsert)                                                                                                                                                                                                        |
| 10  | 미국 순유동성    | - (키 없으면 생략)                                                                                           | FRED `WALCL`, `WDTGAL`, `RRPONTSYD`                           | W · `4W`, `13W`, `52W` `%`         | `WALCL`·`WDTGAL`(백만 달러) 대비 `RRPONTSYD`(십억 달러 × 1000) 단위 통일                                                                                                                                                                                  |
| 11  | 신용·변동성·유가 | 토스 ETF 일봉(근사 표시)                                                                                     | FRED `BAMLH0A0HYM2`, `VIXCLS`, `DCOILWTICO`                   | D · `1D/1W/1M/3M/1Y`               | `BAMLH0A0HYM2`는 최근 3년치만 제공하므로 로컬 SQLite 누적 보관                                                                                                                                                                                            |

## 3. 시계열 변화량·커브 국면 및 산업·보유종목 연결 규칙

### 3.1 변화량 및 장단기 커브 5상태 전사 분할

- 금리·스프레드(`RateOrSpread`)는 절대 차분 $\Delta^{\text{bp}}_k = 100 \times (x_t - x_{t-k})$ 로 계산한다. 양수 전용 계열(`StrictlyPositiveIndex`: 주가지수·환율·물가지수, $x_{t-k} > 0$ 필수)은 상대 변화율 $r^{\%}_k = ((x_t / x_{t-k}) - 1) \times 100$ 으로 계산하고, 0 이하가 가능한 원자재 선물 계열(`SignedPrice`: WTI 원유 등)은 $x_t > 0$ 이고 $x_{t-k} > 0$ 일 때만 상대 변화율을 쓰며 그 외에는 달러 절대 차분 $\Delta^{\$}_k = x_t - x_{t-k}$ 타입(`ChangeBasis::AbsolutePrice`)으로 반환한다.
- 월별 지표 3개월 연율화는 $x_{t-3} > 0$ 일 때 $((x_t / x_{t-3})^4 - 1) \times 100$ 이다(고정 정밀도 `Decimal` 4제곱 곱셈).
- 장단기 스프레드 $S_t = y_{\text{long}, t} - y_{\text{short}, t}$ 의 레벨 국면:
  - $S_t < 0$: `Inverted`
  - $0 \le S_t < 0.25\%\text{p}$: `Flat`
  - $0.25\%\text{p} \le S_t < 1.25\%\text{p}$: `Normal`
  - $S_t \ge 1.25\%\text{p}$: `Steep`
- 21영업일 변동폭 $\Delta S = \Delta y_{\text{long}} - \Delta y_{\text{short}}$ 기준 동태적 커브 5상태(중첩 0건·사각지대 0건으로 $\mathbb{R}^2$ 전 평면 분할):
  - `Unchanged`: $|\Delta S| < 5\text{bp}$
  - `BullSteepening`: $\Delta S \ge +5\text{bp}$ 이고 $|\Delta y_{\text{short}}| > |\Delta y_{\text{long}}|$
  - `BearSteepening`: $\Delta S \ge +5\text{bp}$ 이고 $|\Delta y_{\text{long}}| \ge |\Delta y_{\text{short}}|$
  - `BullFlattening`: $\Delta S \le -5\text{bp}$ 이고 $|\Delta y_{\text{long}}| > |\Delta y_{\text{short}}|$
  - `BearFlattening`: $\Delta S \le -5\text{bp}$ 이고 $|\Delta y_{\text{short}}| \ge |\Delta y_{\text{long}}|$

### 3.2 잡음 업종 4중 제거 게이트 및 표준 25산업군 매핑

1. **Tier 1 오버라이드(`industry_mapping_override`)**: 한국 복합 지주사·대기업 및 SIC 코드가 노후화된 미국 빅테크·플랫폼 종목을 SQLite 마스터 테이블에서 우선 매핑한다(내부 표준 11섹터·25산업군 열거형 및 사용자 수동 오버라이드 전용).
2. **Tier 2 공식 코드 매핑**: 한국 OpenDART `company.json`의 `induty_code`(KSIC 11차)와 미국 SEC `submissions`의 `sic` 4자리 코드를 내부 표준 11섹터·25산업군 정적 테이블로 변환한다.
3. **Tier 3 토스 세분화 업종 잡음 제거 게이트**: 아래 4개 조건을 모두 통과한 섹터만 집계한다.
   - 구성 종목 수 5개 이상
   - 합산 시가총액: 국내 3조 원 이상, 미국 300억 달러 이상
   - 합산 20일 평균 거래대금: 국내 500억 원 이상, 미국 5억 달러 이상
   - 1위 종목 시총 비중 70% 초과 시 `SingleStockProxy` 표지 부착

### 3.3 보유 종목 거시 적합도(`PortfolioMacroFit`)

- 각 산업군별 5대 거시 요인(장기금리 상승, 원/달러 상승, 유가 상승, 한국 수출 증가, 신용스프레드·VIX 상승) 민감도 계수 $s_{i,k} \in \{-2, -1, 0, +1, +2\}$ 를 도메인 규칙 테이블로 둔다.
- 개별 보유 종목 적합도는 $\text{MacroFit}_i = \sum_k \text{clip}(z_k / 2, -1, +1) \cdot s_{i,k}$ 로 계산하고, 포트폴리오 비중 $w_i$ 로 가중 합산한다. 원화 약세에 따른 미국 보유자산 환산 효과는 기업 펀더멘털 점수와 분리해 별도 필드로 표시한다.

## 4. OpenDART·SEC EDGAR 9대 재무지표 정규화 및 Q4·TTM 산출

### 4.1 9대 표준 재무지표 추출 규칙

| 지표                          | 한국 OpenDART (`CFS` 우선 → `OFS` 폴백)                                                                 | 미국 SEC EDGAR (`us-gaap` / ADR `ifrs-full`)                                                                                     | 정규화 주의사항                                                             |
| ----------------------------- | ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| 매출액 (`revenue`)            | `IS/CIS`: `ifrs-full_Revenue` → `매출액`, `영업수익`                                                    | `RevenueFromContractWithCustomerExcludingAssessedTax` → `Revenues`                                                               | 태그 변경 경계에서 기간별 폴백 후 연결                                      |
| 영업이익 (`operating_income`) | `IS/CIS`: `dart_OperatingIncomeLoss` → `ifrs-full_ProfitLossFromOperatingActivities` → `영업이익`       | `OperatingIncomeLoss` / `ProfitLossFromOperatingActivities`                                                                      | 은행 등 미공시 금융사는 세전이익으로 대체하지 않고 결측(`Unavailable`) 유지 |
| 지배주주순이익 (`net_income`) | `지배기업의소유주에게귀속되는당기순이익` 우선 → `ifrs-full_ProfitLoss`(`TotalInclNci` 표지)             | `NetIncomeLoss` → `ProfitLoss` → `NetIncomeLossAvailableToCommonStockholdersBasic`                                               | 귀속 기준(`ParentOnly` vs `TotalInclNci`) 명시                              |
| 영업현금흐름 (`ocf`)          | `CF`: `ifrs-full_CashFlowsFromUsedInOperatingActivities` → `영업활동현금흐름`                           | `NetCashProvidedByUsedInOperatingActivities`                                                                                     | **DART·SEC 모두 분기보고서 값이 당기 누적(YTD)**이므로 직전 누적 차감 필수  |
| 자본적지출 (`capex`)          | `CF`: `ifrs-full_PurchaseOfPropertyPlantAndEquipmentClassifiedAsInvestingActivities` → `유형자산의취득` | `PaymentsToAcquirePropertyPlantAndEquipment` → `PaymentsToAcquireProductiveAssets`                                               | 부호 혼재 방지를 위해 절댓값 변환 후 `FCF = OCF - CapEx`                    |
| 총차입금 (`total_debt`)       | 단기차입금 + 유동성장기부채 + 장기차입금 + 사채 (통합태그 중복 합산 금지)                               | `DebtLongtermAndShorttermCombinedAmount` → `LongTermDebt + ShortTermBorrowings`                                                  | 금융업은 산출 제외, 리스부채 포함 여부 분리                                 |
| 현금성자산 (`cash`)           | `ifrs-full_CashAndCashEquivalents` (+ 단기금융상품 별도 합산)                                           | `CashCashEquivalentsAndShortTermInvestments` → `CashAndCashEquivalentsAtCarryingValue + ShortTermInvestments`                    | 제조·빅테크 단기금융상품 누락 방지                                          |
| 자본총계 (`equity`)           | `지배기업소유주지분` 우선 → `자본총계` (자사주 계정 및 현금흐름표 자사주취득·배당 병행 추출)            | `StockholdersEquity` → `StockholdersEquityIncludingPortionAttributableToNoncontrollingInterest` (`TreasuryStockValue` 병행 추출) | 순이익 귀속 기준 일치 및 R-18 자사주 소각 음수자본 판정 지원                |
| 발행주식수 (`shares`)         | `stockTotqySttus.json`의 `distb_stock_co`(유통주식수)                                                   | `CommonStockSharesOutstanding` → `dei:EntityCommonStockSharesOutstanding` (시총 역산과 5% 초과 괴리 시 토스 상장주식수 폴백)     | 주식분할 시차 왜곡 방지를 위해 현재 배수는 시가총액 총액 기준 우선          |

### 4.2 Q4 단독 역산 및 하이브리드 허용오차 TTM 검증

1. **기간 분류**:
   - OpenDART: 재무상태표(`BS`)는 시점 잔액, 손익계산서(`IS/CIS`) `thstrm_amount`는 3개월 단독(`thstrm_add_amount`가 누적), 현금흐름표(`CF`) `thstrm_amount`는 당기 누적(YTD)이다.
   - SEC EDGAR: `fy/fp` 대신 `end - start` 일수로 분류한다(`start` 없음 = 시점 잔액, `70~105일` = 단독 분기, `160~200일` = 6개월 누적, `250~290일` = 9개월 누적, `340~385일` = 연간).
2. **Q4 역산**: 동일 결산연도·동일 연결구분·동일 통화일 때만 `연간 - 3분기 누적`으로 유량(매출·영업이익·순이익·OCF·CapEx)의 Q4 단독 값을 역산한다. 주당 지표(EPS), 가중평균주식수, 재무상태표 항목은 차감 역산하지 않는다.
3. **손익분기점(BEP) 0 나눗셈을 제거한 하이브리드 TTM 검증**: 1차 공식 $\text{TTM}_1 = \text{직전 연간} + \text{당해 누적} - \text{전년 동기 누적}$ 과 2차 공식 $\text{TTM}_2 = \text{최근 4개 단독 분기 합}$ 에 대해 나눗셈 없는 부등식
   $$|\text{TTM}_1 - \text{TTM}_2| \le \max\bigl(0.0050 \times \max(|\text{TTM}_1|, |\text{TTM}_2|),\; 0.0005 \times \text{AvgTA}\bigr)$$
   을 검사한다. 허용오차 초과 시 에러로 중단하지 않고, 중단영업 소급 재작성에 일관된 **`TTM_2`를 채택**하면서 `AccountingQualityFlag::TtmRestatementSuspected` 경고를 기록한다.

### 4.3 결정론적 3축 어닝 서프라이즈 판정 (무차원 정규화 `sqrt_r4`)

1. **축 1 시계열 SUE (오버플로·미수렴 원천 차단 수식)**:
   - 조 단위 원화 금액을 직접 제곱할 때 발생하는 `Decimal` 오버플로와 뉴턴-랩슨 반복 미수렴을 원천 차단하기 위해, 평가 기준 시가총액 $\text{MarketCap}_{t-1} > 0$ 으로 먼저 나눈 **무차원 분기 이익 증감률** $\tilde{e}*q = (\text{OP}*q - \text{OP}*{q-4}) / \text{MarketCap}*{t-1}$ ($q = 1..8$)을 정의한다($\text{SUE}_{\text{mcap}, t} \equiv \tilde{e}_t$).
   - 무차원 표본분산 $V_{\tilde{e}} = \frac{1}{7} \sum_{q=1}^8 (\tilde{e}_q - \bar{\tilde{e}})^2$ 에 대해 $V_{\tilde{e}} == 0$ 이면 $\sigma_{\tilde{e}} = 0.0000$ 을 즉시 반환하고, $V_{\tilde{e}} > 0$ 이면 초기값 $x_0 = \max(V_{\tilde{e}}, 1.0000)$ 에서 $x_{k+1} = \text{round}_6((x_k + V_{\tilde{e}} / x_k) \times 0.5)$ 를 최대 **64회** 반복(`|x_{k+1} - x_k| <= 0.000001` 수렴 시 조기 종료, $V_{\tilde{e}}$ 가 무차원 소수이므로 16회 이내 수렴 보장)해 $\sigma_{\tilde{e}}$ 를 구한다.
   - 그 뒤 $\text{SUE}_{\text{vol}, t} = \tilde{e}*t / \max(\sigma*{\tilde{e}},\ 0.0010)$ 으로 산출한다(원화 기준 식 $\Delta E_t / \max(\sigma_{\Delta E},\ 0.0010 \times \text{MarketCap}_{t-1})$ 과 수학적으로 100% 동치). `+1.5` 이상 `StrongBeat`, `+0.5~+1.5` `Beat`, `-0.5~+0.5` `InLine`, `-1.5` 이하 `StrongMiss`로 판정하며 적자·흑자 전환은 별도 표지를 붙인다.
2. **축 2 가속도·현금 질**: 매출·영업이익 YoY 가속도 및 현금전환율(`OCF_TTM / NI_TTM`, `NI_TTM <= 0` 이면 비율 산출 생략 후 부호 조합 열거형으로 판정).
3. **축 3 거래소 캘린더 마감 정렬 실적 공시 반응(`CAR[-1,+1]`)**: 토스 `market-calendar`가 제공하는 해당 거래일의 실제 정규장 마감시각(수능일 순연·미국 조기폐장일 반영)을 $T_{\text{close}}$ 라 할 때, 공시 접수 시각이 개장일이면서 **$t\_{\text{filed}} < T\_{\text{close}}$**(엄격 미만)이면 당일을 $t_0$ 로, **$t\_{\text{filed}} \ge T\_{\text{close}}$**(마감 정각 포함) 또는 휴장일이면 **익영업일을 $t_0$** 로 정렬해 3거래일 벤치마크 초과수익률(`CAR[-1,+1]`)을 계산한다.

## 5. 무료 공식 API 호출 한도 및 캐싱 규칙

| 소스                      | 인증                                     | 호출 한도 (보수 운용 기준)                                              | 권장 캐싱 주기                                                            |
| ------------------------- | ---------------------------------------- | ----------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| 한국은행 ECOS (`BokEcos`) | 선택 무료 키(경로 마스킹 필수)           | 초당 1건 이하 직렬 호출                                                 | 일별 지표 1일 1회(18:00 KST 이후), 월별 지표 발표일 익일 1회              |
| 미국 FRED                 | 선택 무료 키                             | 분당 120건 / 초당 2건 이하                                              | 일별 지표 매일 오전 1회, 주별 금요일 1회                                  |
| 미 재무부 금리 XML        | 불필요                                   | 일 1회 조회                                                             | 당월분 1일 1회, 마감 연·월 영구 캐시                                      |
| 금융감독원 OpenDART       | 선택 무료 키                             | 전체 합산 일 20,000건(50% 도달 시 주기 완화, API-5)                     | 확정 재무제표 영구 캐시(`rcept_no` 변경 시만 갱신), 기업개황 분기 1회     |
| 미국 SEC EDGAR            | 불필요 (`User-Agent` 연락처 필수, API-6) | 전체 초당 10건 한도 중 재무 백필 워커는 **초당 최대 4건**으로 분리 제한 | `companyfacts`는 신규 `10-K/10-Q/20-F` 접수 감지 시에만 갱신 후 영구 캐시 |

## 6. 주요 출처

- 한국은행 ECOS Open API 개발가이드 (`https://ecos.bok.or.kr/api/`)
- 국가데이터처 2025년 기준 소비자물가지수 개편 공표 안내 (`https://mods.go.kr/`)
- 미국 세인트루이스 연준 FRED API 공식 문서 (`https://fred.stlouisfed.org/docs/api/fred/`)
- 금융감독원 OpenDART 개발가이드 DS001·DS002·DS003 (`https://opendart.fss.or.kr/guide/main.do`)
- 미국 SEC EDGAR Application Programming Interfaces & Fair Access (`https://www.sec.gov/search-filings/edgar-application-programming-interfaces`)
- Livnat & Mendenhall (2006), _Comparing the Post-Earnings Announcement Drift for Surprises Calculated from Analyst and Time Series Forecasts_, Journal of Accounting Research
