# R-20: 상시 확률·규칙 피드백 UX와 행동재무학 기반 과잉매매 방지 설계

- 확인일: 2026-12-06
- 목적: 매수·매도 조건 미충족 시 `"지금은 신호가 없어요"` 한 줄만 띄워 피드백이 단절되는 문제를 해소하되, 상시 지표 노출이 유발하는 50% 착시와 임계 직전 수동 과잉매매(Near-Miss Trading)를 행동재무학·HCI 장치로 차단한다.

## 1. 요약

1. 실제 주문 신호(`SignalActive`)와 `[주문]` 버튼 활성화는 **ADR 0204(`B1` 엄격 충족 $k\_{\text{strict}} = 6$ 및 거래량 정상 · `S2` `3×ATR` 추적 손절)와 1:1 동치**로 고정해 평가 동등성을 지킨다. 평상시 주 화면 카드에는 보유 종목의 `3×ATR` 손절선 안전 여유폭(`ADR 0212 stop_preview` 재사용)과 미보유 후보의 `B1` 엄격 충족 현황($k_{\text{strict}}/6$), 그리고 읽기 전용 보조 지표인 AI 목표 선도달 확률 `p`(`0~70%` 캡 기준)를 함께 표시한다.
2. 비전문가의 50% 이분법 착시와 상대비율 과장을 막기 위해 주 수치(`%`) 옆에 **기본 확률(`p₀`) 대비 절대 퍼센트포인트 격차(`%p`)**와 **고정 분모 자연 빈도(`비슷한 조건 100번 중 약 N번`)**를 병기한다.
3. 기준 근접(`NearThreshold`) 구간에서는 도박사의 근접 실패 보상회로와 목표 구배 가속을 억제하기 위해 **보류 사유(미충족 조건 결손폭 또는 왕복 비용·오차 여유분)와 가장 강한 반대 논거를 최상단에 먼저 펼치고**, 긍정 근거는 접힘(`Disclosure`)으로 두며, 강조 배지(`Badge tone="primary" | "alert"`)와 주문 버튼은 `SignalActive` 상태에서만 해제한다.
4. 판정 완료 표본 30건 미만 구간에서도 화면을 가리지 않고 누적 검증 진행도(`k/30건`)를 투명하게 병기하며, `settings/status` 밖 화면 문구에서는 `UX-6` 금지어(`"보정"`, `"세션"`, `"사전 점검"`, `"토큰"`, `"격리"`, `"큐"`, `"프로필"`, `"MCP"`)를 절대 쓰지 않는다.
5. 경계 깜빡임(Chattering)을 억제하는 히스테리시스는 2값 내부 래치 `HysteresisLatch ∈ {Calm, Armed}`를 입출력으로 갖는 **단일 완전함수(Total Function)** 로 정의해 장 마감·갭상승 경유를 포함한 모든 입력 조합에서 사각지대 0건·분기 중첩 0건을 보장한다.

## 2. 비대칭 지표 전달 및 디자인 시스템(`shared/ds`) 매핑 규칙

| 요소               | 채택 규격 (`shared/ds` 공개 컴포넌트 준수)                                                                                                                                                                                                                                    | 배제한 방식과 이유                                                                                                                        |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| 확률·기준 표시     | 1차 출시는 보호 파일(`shared/ds/index.ts`, `tokens.css`) 변경 없이 공개 `Probability`·`Percent`·`Badge` 조합으로 `현재 추정 p (최대 70%+ 표기)`와 `기본 확률(28%) 대비 +7%p` 격차를 정량 표시한다(전용 SVG `ThresholdBulletGauge` 컴포넌트는 별도 DS 공개 승인 작업으로 분리) | `0~100%` 원형 계기판(각도 오차), 독자 점수화(`"72점"` — 사후 Brier 적중률 검증 파괴), 기각된 확률 매수선 `T_buy`를 실거래 기준으로 재도입 |
| 수치·빈도 병기     | 주 수치 `35%` + 절대 격차 `기본 확률(28%)보다 +7%p 높음` + 보조 문구 `비슷한 조건 100번 중 약 35번 목표가에 먼저 닿는 수준`                                                                                                                                                   | 상대비율(`"평균보다 25% 높음"` — 저확률 격차 과장), 가변 분모(`"3번 중 1번"` — 이해도 급락)                                               |
| 보유·미보유 비대칭 | **보유 종목**: `S2` `3×ATR(14)` 손절선 가격과 현재가 여유폭(`%` 및 원/달러) + AI 참고 확률 표시. **미보유 후보**: `B1` 6조건 엄격 충족 개수($k_{\text{strict}}/6$) + AI 참고 확률만 표시하고 매도 손절선은 절대 표시하지 않음                                                 | 미보유 종목에 매도선 동시 표시(공매도 미지원 앱에서 시각 혼선 유발)                                                                       |
| 배지 톤 매핑       | `Badge`의 실제 지원 톤 3종(`"neutral" \| "primary" \| "alert"`)에 맞춰 `WatchNeutral`·`NearThreshold`·`MarketClosedStandby` → `tone="neutral"`, 매수 `SignalActive` → `tone="primary"`, 손절 `SignalActive` 및 위험공시 경고 → `tone="alert"`로 엄격 매핑                     | 존재하지 않는 황색(`warning`) 배지 톤 가정 또는 `features/**` 내 임의 `className`·소문자 태그 사용(ESLint 차단)                           |

## 3. 아차 사고(Near-Miss) 과잉매매 4중 방어 아키텍처

1. **정보 위계 역전(Consider-the-Opposite)**:
   - `NearThreshold` 구간에서는 ① 보류 사유(미보유 시 미충족 1개 조건명·결손폭 또는 거래량 과열 안내 및 2026년 국내 증권거래세 `0.20%` 포함 왕복 비용 안내, 보유 시 손절선 여유폭 축소 안내)와 ② 가장 강한 반대 논거 1줄을 기본 펼침으로 최상단에 두고, ③ 긍정 근거와 출처는 접힘(`Disclosure`) 상태로 둔다.
2. **목표 구배 착시 카피 및 `UX-6` 금지어 차단**:
   - `"매수 기준 95% 달성"`, `"딱 1조건만 남음"` 같은 문구를 금지하고 `"매수 기준 6개 중 5개 충족 · 아직 보류 구간이에요"`처럼 미달·보류 프레임으로 고정한다.
   - 사용자 노출 문구에서 `"세션"` 대신 **`"거래 시간"`·`"장 상태"`**(`"KRX 정규장"`, `"NXT 거래 시간"`, `"장 마감"`), `"보정"` 대신 **`"적중 기록 반영"`**, `"사전 점검"` 대신 **`"기준 확인"`** 만 사용한다.
3. **엄격한 강조·버튼 게이팅**:
   - 평상시 관망과 기준 근접 구간은 모두 중립(`neutral`) 배지만 허용하며, 강조 배지와 `[주문]` 버튼은 오직 장 운영 시간 내 `SignalActive` 상태에만 노출한다. 깜빡임 효과는 쓰지 않는다.
4. **주문 안전 불변식 유지**:
   - `[주문]` 클릭 시 수량·가격은 코드가 계산한 제안값을 그대로 쓰며, 코어가 최신 호가로 재검증해 띄우는 네이티브 주문 요약 창과 macOS 본인 확인(Touch ID 등, `SEC-5`·`SEC-8`)을 통과해야만 전송된다.

## 4. 콜드 스타트 3단계 및 완전함수(`HysteresisLatch`) 4단계 상태 전이

### 4.1 판정 표본 누적 단계 (`UX-6` 금지어 미사용)

| 단계      | 판정 완료 건수 | 화면 표시 및 안내 문구 방향                                                                                      |
| --------- | -------------- | ---------------------------------------------------------------------------------------------------------------- |
| `Cold`    | `0 ~ 29건`     | 추정 확률 `p`와 오차 대역을 정상 노출하고 `"아직 실제 적중 기록을 모으는 기간이에요 (k/30건 판정 완료)"` 안내    |
| `Warming` | `30 ~ 199건`   | 실제 적중 기록을 반영한 확률을 표시하고 성적표 연결 배지 제공 (`"지금까지 N건의 판정 기록을 반영한 확률이에요"`) |
| `Mature`  | `200건 이상`   | 상단 안내 배지를 걷어내고 하단 성적표 요약(구간별 실제 적중률·Brier 점수)만 간결하게 유지                        |

### 4.2 보유 여부별 단일 완전함수 상태 전이 명세 (`(CardState, NextLatch) = step(PriorLatch, MarketState, Inputs)`)

- **내부 래치 타입**: `HysteresisLatch ∈ {Calm, Armed}` (최초 기본값 `Calm`). 직전 출력 `CardState`를 분기 조건으로 쓰지 않고 **오직 `PriorLatch` 하나만으로** 임계폭 $\theta(\text{Calm}) = 3.00,\ \theta(\text{Armed}) = 5.00$ 을 선택한다.
- **입력 변수 정의**:
  - AI 확률 $p$ 는 상태 전이 입력에 일절 관여하지 않는다.
  - $k_{\text{strict}} \in \{0..6\}$: 완충 없는 **엄격 `B1` 충족 조건 개수**.
  - $d_{\text{unmet}} \ge 0.00$: $k_{\text{strict}} = 5$ 일 때 유일한 미충족 조건의 `%p` 결손폭. 연속 비율 4조건(`CloseAboveLongAverage`: $MA_{60} > 0$ 일 때 $\max(0,\ (MA_{60} - C_t)/MA_{60} \times 100)$, `ShortAverageAboveLong`: $MA_{60} > 0$ 일 때 $\max(0,\ (MA_{60} - MA_{20})/MA_{60} \times 100)$, `NearYearHigh`: $H_{252} > 0$ 일 때 $\max(0,\ (0.90 H_{252} - C_t)/(0.90 H_{252}) \times 100)$, `IndexOutperformance`: $\max(0,\ (R_{\text{bench}, 20d} - R_{\text{stock}, 20d}) \times 100)$)에 대해서만 `Continuous(d_unmet)`($0.00 \le d_{\text{unmet}}$, 등호 경계 포함)으로 정의하며, 분모 `0` 이하 또는 이산 조건(`SqueezeBreakout`, `NearYearHigh` 200봉 미달, `NoRiskDisclosure` 거짓) 미충족은 `DiscreteUnmet`으로 분류한다.
  - $m_t = ((C_t - L_{\text{stop}, t}) / C_t) \times 100$: $C_t > 0$ 일 때 `ADR 0212 stop_preview` 손절선 대비 현재가 여유폭(`%`, $C_t \le 0$ 비정상 시세는 데이터 오류 처리).

- **순차 완전함수 평가 규칙 (`if / else if / else` — 중첩 0건·사각지대 0건)**:
  1. **거래 시간 외 가드 (`MarketState != Open` 또는 단일가 경계)**:
     - 반환: `(CardState::MarketClosedStandby, PriorLatch)` — 주문 버튼 비노출, 내부 래치 `PriorLatch`는 변경 없이 그대로 보존.
  2. **미보유 종목 (`MarketState == Open`)**: $\theta = \text{match PriorLatch \{ Calm => 3.00, Armed => 5.00 \}}$
     - `if` $k_{\text{strict}} == 6$ 이고 `VolumeOutcome::Normal`: 반환 `(CardState::SignalActive, HysteresisLatch::Armed)` (`ADR 0204 B1` 1:1 동치; 갭상승 직행 시에도 `Armed`로 래치 갱신)
     - `else if` `NoRiskDisclosure` 참이고 $\bigl((k_{\text{strict}} == 6 \text{ 이고 } \text{Overheated}) \lor (k_{\text{strict}} == 5 \text{ 이고 } \text{Continuous}(d_{\text{unmet}}) \le \theta)\bigr)$: 반환 `(CardState::NearThreshold, HysteresisLatch::Armed)`
     - `else`: 반환 `(CardState::WatchNeutral, HysteresisLatch::Calm)` (위 두 조건 미충족 전 구간 — `Calm` 상태에서 $3.00 < d_{\text{unmet}} \le 5.00$ 인 구간 포함 — 전량 귀속)
  3. **보유 종목 (`MarketState == Open`, $C_t > 0$)**: $\theta = \text{match PriorLatch \{ Calm => 3.00, Armed => 5.00 \}}$
     - `if` $C_t < L_{\text{stop}, t}$: 반환 `(CardState::SignalActive, HysteresisLatch::Armed)` (`ADR 0204 S2` 1:1 동치; 급락 직행 시에도 `Armed`로 래치 갱신)
     - `else if` $0.00 \le m_t \le \theta$: 반환 `(CardState::NearThreshold, HysteresisLatch::Armed)` ($C_t \ge L_{\text{stop}, t}$ 이므로 $m_t \ge 0.00$ 항상 성립)
     - `else`: 반환 `(CardState::WatchNeutral, HysteresisLatch::Calm)` (`Calm` 상태에서 $3.00\% < m_t \le 5.00\%$ 인 구간 및 $m_t > 5.00\%$ 전 구간 누락 없이 귀속)

- **관심 후보 연속성 보존**: 미보유 후보 종목의 `NextLatch == HysteresisLatch::Armed`(`NearThreshold`·`SignalActive` 및 장 마감 중 보존 상태 포함)인 동안에는 ADR 0203의 7일 노출 중복 제외 필터를 면제한다.
- **대조적 변화 요인(`DeltaReason`)**: 직전 추정 대비 $|\Delta p| \ge 5\%\text{p}$ 이거나 `CardState`가 전이된 경우에만 `"이전 추정 대비 +9%p 변화"`와 촉발 공시·조건 변화 1줄, 최근 14거래일 확률 추이 미니 `LineChart`를 함께 표시한다.

## 5. 주요 출처

- Barber & Odean (2000, 2008); Barber, Huang, Odean & Schwarz (2022), _Attention-Induced Trading and Returns_
- Clark et al. (2009), _Gambling Near-Misses Enhance Motivation to Gamble_, Neuron
- Few (2013), _Bullet Graph Design Specification_, Perceptual Edge
- Gigerenzer et al. (2005); Woloshin & Schwartz (2011); Spiegelhalter (2011, 2017), 확률 및 불확실성 커뮤니케이션 실증 연구
- Lord, Lepper & Preston (1984), _Considering the Opposite: A Corrective Strategy for Social Judgment_
- UK Financial Conduct Authority (2022, 2024) & Ontario Securities Commission (2022, 2024), 디지털 트레이딩 앱 행동 실험 보고서
