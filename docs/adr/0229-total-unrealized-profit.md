# ADR 0229: 내 현황 총평가에 전체 평가손익과 통화별 평가손익을 보이고, 합산할 수 없는 이유를 숨기지 않는다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시("내 현황 총평가 영역에 전체 평가손익(금액·수익률)과 통화별 평가손익을 보인다. 환율을 못 읽어 합산이 안 되는 경우와 매입가가 없는 종목은 숨기지 말고 이유를 보여라")
- 관련 작업: `gihwan-dev/total-unrealized-pnl`
- 반영한 코드: `crates/domain/src/unrealized_pnl.rs`(`unrealized_summary`, `UnrealizedSummary`, `UnrealizedPnl`, `UnrealizedGap`), `apps/desktop/src-tauri/src/ipc/portfolio/unrealized.rs`(`UiUnrealized`), `apps/desktop/src-tauri/src/ipc/portfolio.rs`, `apps/desktop/src-tauri/ipc/responses/get_portfolio.json`, `apps/desktop/src/shared/ipc/unrealized-schema.ts`, `apps/desktop/src/shared/ipc/portfolio-wire.ts`, `apps/desktop/src/features/portfolio/ui/UnrealizedPnl.tsx`, `apps/desktop/src/features/portfolio/ui/CurrencyTable.tsx`, `harness/screen-audit/scenario-data.mjs`

## 맥락

총평가 카드는 원화로 환산한 총평가와 오늘 손익, 기간 수익률만 보였다. 보유 종목 표에는 종목별 평가손익이 있지만, 계좌 전체가 매입 원금 대비 얼마나 벌었는지는 어디에도 없었다. 원화와 달러 종목을 함께 가지면 합산에 환율이 필요하다. 환율이나 현재가를 못 받았을 때 0으로 치면 틀린 손익이 그럴듯하게 보인다. 매입가가 0으로 들어온 종목(입고·무상 등)은 평가액 전체가 손익처럼 잡혀 수익률을 크게 부풀린다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 계산은 `domain::unrealized_summary`가 `PortfolioValuation`에서 한다. 통화별로 선택된 손익 합계와 매입 원금 합계가 모두 완전할 때만 그 통화 값을 낸다 | 금액·비율 계산은 domain에서만 한다(AGENTS.md 7). 토스가 준 계좌 합계가 있으면 `PortfolioValuation`이 이미 그것을 우선하므로 같은 출처를 따른다 | TS에서 종목 손익을 더하기 |
| 달러 손익과 원금은 총평가가 쓴 것과 같은 환율(`valuation_fx_rate`)로 원화 환산해 원화 값과 더한다. 달러가 0이 아니면 정확도는 근사(`approximate`)다 | 총평가와 다른 시각·종류의 환율을 쓰면 두 숫자가 서로 맞지 않는다. 화면은 "달러 손익은 총평가와 같은 환율로 원화 환산한 근사값"이라고 적는다 | 손익만 따로 최신 환율로 환산 |
| 수익률 분모는 매입 원금 합(원화 환산)이다. "전체 평가손익" 값 아래에 "매입 원금 ○○원 대비"를 함께 보인다 | 무엇 대비인지 밝힌다. 총자산(현금 포함) 대비와 섞이지 않는다 | 총평가 대비 수익률 |
| 합산할 수 없으면 0 대신 이유를 낸다: 환율 없음(`missing-fx`) → "환율을 받지 못해 원화·달러 합산 대기", 현재가 없음(`missing-price`) → "현재가를 받지 못한 종목이 있어 계산 대기", 그 밖의 산술 실패(`not-computable`) → "계산 불가". 환율이 없어도 통화별 값은 그대로 보인다 | 화면은 데이터 없음·읽기 실패·준비됨을 구분하고 값을 지어내지 않는다 | 빠진 쪽을 0으로 치고 합산 |
| 매입가가 0인 종목은 손익 합계에서 빼고(원금 기여도 0), 뺀 종목 수를 카드 아래 설명에 "매입가가 없어 평가손익에서 뺀 종목 수"로 보인다. 근사 환산 안내도 같은 설명 영역에 둔다. 수는 domain이 세고, 0이면 IPC가 값을 보내지 않는다 | 평가액 전체를 손익으로 넣으면 수익률이 부풀려진다. 빼되 숨기지는 않는다. 표시 여부 판단을 TS에 두지 않는다. 안내를 값 칸에 넣으면 행이 높아지고 숫자가 혼자 줄바꿈됐다(화면 검토) | 매입가 0 종목을 그대로 포함, 조용히 제외, 값 칸 안의 안내 |
| 매입 원금이 0인 통화(보유 없음 등)는 손익 0 대신 `empty` 상태로 보낸다. 통화 칸에는 손익 줄을 그리지 않고, 합계가 `empty`면 "매입 원금이 있는 보유 종목 없음"을 보인다 | 보유가 없는 달러 행에 "$0 / 0%" 손익을 붙이면 값이 있는 것처럼 읽힌다 | 0 손익 표시 |
| 통화별 평가 표는 열을 더하지 않고, "보유 평가" 칸의 평가액 아래에 그 통화의 평가손익(금액·수익률 두 줄)을 쌓는다. 응답에 통화별 손익이 있으면 머리글을 "평가·손익"으로 바꾼다. 원화는 원, 달러는 달러, "달러의 원화 환산액" 행에는 달러 손익의 원화 환산을 쌓는다. 통화 칸의 이유는 짧게("현재가 없어 손익 대기", "환율 없어 손익 대기", "손익 계산 불가") 쓴다 | 총평가 카드의 오른쪽 표는 넓은 화면에서도 폭이 좁아, 네 번째 열이나 한 줄 손익을 넣으면 "통화"·"매수가능금액" 머리글이 세로로 꺾였다(화면 검토). 옛 저장 응답(필드 없음)의 표시와 환산 행의 기존 세 칸도 그대로다 | 네 번째 "평가손익" 열, 별도 표 |
| 보유 종목 표의 통화 묶음별 합계 행은 이번에 넣지 않는다 | 총평가 카드의 통화별 평가 표가 같은 통화별 평가액·평가손익 합계를 보이므로 겹친다. 보유 종목 표는 손절선 열(ADR 0223)까지 더해져 합계 행이 행 높이·열 정렬을 흔든다 | 묶음마다 합계 행 |

### 조사한 것

- 실현손익과 배당: domain에 자료가 있다(`Lot::realized_gain` `crates/domain/src/lot.rs`, 거래 종류 `TransactionKind::Dividend`). 다만 현황 응답에는 실려 오지 않아 이번에는 평가손익(미실현)만 보이고, 화면 이름도 "평가손익"으로 둔다. 실현손익·배당을 구분해 보이려면 거래내역 집계를 현황 응답에 더하는 별도 결정이 필요하다.
- "기간 수익률 · 최대 낙폭(1년) 계산 대기"의 원인: 기간 수익률 결과는 메모리(`PerformanceBook`)에만 있고, 계산은 하루 평가 스냅숏 작업(`DailyValuationJob`)의 `missing_days`(`apps/desktop/src-tauri/src/platform/scheduled_ports.rs`)에서만 시작된다. 앱을 켠 뒤 그 작업이 아직 돌지 않았으면 결과도 진행 중 표시도 없어 `Waiting`(`apps/desktop/src-tauri/src/performance_book.rs`)으로 남는다. 고치는 일은 별도 과제다.

### 검증

- `crates/domain/src/unrealized_pnl/tests.rs`: 원화만(정확), 원화+달러(같은 환율, 근사), 환율 없음(통화별은 유지, 합계는 `MissingFx`), 현재가 없음, 매입가 0 종목 제외와 수, 토스 합계 우선, 오류 매핑.
- `apps/desktop/src-tauri/src/ipc/portfolio/unrealized_tests.rs`: 와이어 값(부호, 원금, 근사, 원화 환산, 뺀 종목 수)과 이유 상태.
- `apps/desktop/src/shared/ipc/portfolio-unrealized.test.ts`: 녹화 응답 파싱, 이유 상태, 어긋난 모양 거절, 옛 응답 호환.
- `apps/desktop/tests/portfolio-unrealized.test.mjs`: 화면의 전체 평가손익 행, 통화 표의 평가·손익 칸, 설명 영역의 안내, 이유 문구와 `empty`.

## 남은 한계

- 매입가가 0인 종목의 현재가를 못 받으면 그 종목을 뺄 손익을 알 수 없어 그 통화 전체를 "계산 대기"로 둔다.
- 뺀 종목의 이름은 보이지 않는다. 보유 종목 표에서는 수익률 0%로 보인다.
- 화면 감사 시나리오(`harness/screen-audit/scenario-data.mjs`)의 현황 자료에 평가손익 필드를 더해, 창 채움 감사가 새 행과 설명을 함께 본다.
