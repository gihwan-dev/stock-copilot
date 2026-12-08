# ADR 0241: 토스 실시간 웹소켓 제품 조립(T-17)과 주문 체결 추적(O-11)·주문 대조(O-25) 실배선

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 항목 84 PR-6a 구현 과제 지시
- 관련 작업: `gihwan-dev/gap-pr6a`, `T-17`, `O-11`, `O-25`, ADR 0164, ADR 0205, ADR 0211
- 반영한 코드: `crates/adapters/broker-toss/src/ws.rs`(`TossWsClient::replace_market_master`), `crates/adapters/store-sqlite/src/order_ledger.rs`(`StoredPreparedSubmission`, `load_prepared_submissions`), `apps/desktop/src-tauri/src/toss_stream.rs`(`TossStreamRuntime`, `TossStreamRenewal`, `TossStreamSlot`, `StreamSubscriptionSubscriber`), `apps/desktop/src-tauri/src/order_tracking.rs`(`OrderSubmissionJournal`, `HybridSubmissionLedger`, `OrderTrackingService`, `OrderTrackingState`, `OrderTrackingSubscriber`), `apps/desktop/src-tauri/src/ipc/orders.rs`·`transactions.rs`(`TransactionsScope::Orders`, `load_order_history`), `apps/desktop/src-tauri/src/ipc/self_check.rs`·`board.rs`(`UiOrderReconciliation`, `UiCheckKind::OrderReconciliation`), `apps/desktop/src-tauri/src/main.rs`(`live_toss_read_with_ws`, `StreamMasterFeed`, `product_order_tracking`, `stop_runtime_tasks`), `apps/desktop/src/features/orders/`(`OrdersScreen`), `apps/desktop/src/features/status/`(`OrderReconciliationCard`)

## 맥락

1. `apps/desktop/src-tauri/src/main.rs`가 `TokenManager`에 `NoStreamRenewal` 스텁을 꽂아 두어 `broker-toss`의 `TossWsClient`가 제품 런타임에 연결되지 않았다(`T-17`).
2. `crates/application`의 `TrackSubmittedOrders`와 `ReconcileSubmittedOrders`가 `src-tauri` 어디에서도 호출되지 않았고, 사용자가 주문 진행 상태를 보는 주문 내역 보조 화면(`O-11`)과 `고급 > 상태`의 토스 주문 대조 결과 표시(`O-25`)가 빠져 있었다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `main.rs`의 `NoStreamRenewal`을 제거하고 `TossStreamRuntime`과 `TossStreamRenewal::live`를 `product_toss`에 조립한다. 연결 실패·네트워크 단절·재연결 한도 초과 시 토큰 발급(`TokenManager::issue`)을 실패시키지 않고 `StreamRuntimeState::FallbackRest`로 전환해 REST 경로를 유지하며, 앱 종료(`run_primary`)에서 `stop_runtime_tasks`로 수신 태스크와 소켓을 정리한다 | 토스 키 미연결·오프라인·웹소켓 일시 장애가 앱 전체 REST 조회나 시작을 막아서는 안 되며, 토큰 갱신과 종료 시 백그라운드 태스크 누수가 없어야 한다 | 웹소켓 실패를 `TokenError::Renewal`로 올려 토큰 발급까지 차단(REST 폴백 불가), `main.rs` 테스트용 `live_toss_read` 시그니처를 깨뜨려 기존 `.rs` 테스트 수정(`test-diff` 위반) |
| `TossWsClient::master`를 내부 `RwLock<Arc<MasterInstrumentFacts>>`로 두고 `replace_market_master`를 추가해 `StreamMasterFeed::install`이 REST 브로커와 웹소켓 클라이언트 양쪽에 최신 종목 마스터를 동기화한다. 구독 대상은 계좌·보유·관심종목 변경 이벤트(`StreamSubscriptionSubscriber`)로 자동 갱신한다 | 앱 시작 시 마스터가 비어 있어도 종목 마스터 동기화 직후 실시간 시세·체결 프레임이 즉시 내부 종목 식별자로 해석되어야 한다 | `TossWsDeps` 시그니처 변경(기존 `broker-toss` 통합 테스트 수정 유발) |
| 주문 대조(`ReconcileSubmittedOrders`)의 로컬 원장은 기존 SQLite 표(`audit_log` + `proposal_drafts` + `signal_masters`)에서 준비된 제출을 복원하는 `store_sqlite::load_prepared_submissions`와 실행 중 제출 응답을 즉시 기록하는 `OrderSubmissionJournal`을 `HybridSubmissionLedger`로 결합한다 | 새 SQLite 마이그레이션과 스키마 스냅샷·기존 마이그레이션 테스트 변경 없이 영속 제출 이력과 실시간 접수·거절·미확인 결과를 모두 대조할 수 있다 | 새 SQLite 마이그레이션 추가(기존 `store-sqlite` 고정 테스트 수정 필요) |
| `OrderTrackingService`는 `TrackSubmittedOrders`·`ReconcileSubmittedOrders`를 제출 직후(`StoredSubmissionLedger::record_outcome`), 도메인 이벤트(`OrderTrackingSubscriber`), 주기 토스 점검(`start_toss_check`), 화면 조회(`get_order_history`, `get_status`)에서 실행하고, 체결·종결 전환 시 `HoldingsSync`를 즉시 호출한다. 부분 갱신 실패(`RefreshHealth::PartialFailure`)와 대조 불일치·미완료·실패는 숨기지 않고 화면과 `SelfCheckBoard`에 그대로 올린다 | 오류를 숨기지 않고(`RV-15`) 실시간·주기·수동 경로 모두에서 최신 체결 상태와 불일치 경고를 일관되게 유지한다 | 실패한 주문 조회를 조용히 건너뛰고 정상으로 표시 |
| `O-11` 주문 내역 화면은 `/orders` 읽기 전용 보조 화면(`OrdersScreen`)으로 두고 대시보드 `신호` 카드의 `주문 내역` 버튼으로 진입한다. 취소·정정 버튼을 두지 않고 토스증권 앱 안내만 표시한다. `O-25` 주문 대조 상태와 불일치 목록은 `get_status`의 `order_reconciliation`과 `고급 > 상태`의 `OrderReconciliationCard`에 쉬운 일상 한국어로 표시한다 | 설계 문서(`O-11`, `O-25`, `P-9`, `UX-6`)의 읽기 전용 보조 화면·단순함 원칙을 지키면서 기존 홈/신호 화면 레이아웃과 계약을 유지한다 | 홈 화면에 주문 표를 직접 삽입해 대시보드 밀도와 기존 `u09-portfolio` 계약을 흔듦 |

## 검증

- `crates/adapters/broker-toss/tests/websocket_t17.rs`: `TossWsClient` 웹소켓 프로토콜·구독·재연결·체결 이벤트 회귀를 검증한다.
- `crates/adapters/store-sqlite/src/order_ledger/prepared_tests.rs`: `load_prepared_submissions`의 정상 복원·빈 결과·닫힌 저장소 처리를 검증한다.
- `apps/desktop/src-tauri/src/toss_stream/tests.rs`: 로컬 목 HTTP·웹소켓 서버로 실시간 시세·체결 이벤트 수신, 마스터 갱신 반영, 종료 정리, 업그레이드 실패 시 REST 폴백, 키 미연결 유휴 상태를 검증한다.
- `apps/desktop/src-tauri/src/order_tracking/tests.rs`: `TrackSubmittedOrders` 체결 추적, 즉시 보유 동기화, `ReconcileSubmittedOrders` 일치·불일치 탐지, `SelfCheckBoard` 기록, 부분 갱신 실패 노출(`RV-15`)을 검증한다.
- `apps/desktop/src-tauri/src/ipc/orders/tests.rs`: `get_order_history` 스냅샷·요청 엄격성·상태 미등록 오류를 검증한다.
- `apps/desktop/src/shared/ipc/orders-schema.test.ts`, `apps/desktop/src/features/orders/ui/OrdersScreen.test.tsx`, `apps/desktop/src/features/status/ui/OrderReconciliationCard.test.tsx`: Zod 경계 검증과 실제 DOM 렌더링(읽기 전용 버튼 부재, 부분 갱신 경고, 빈/오류 상태, 주문 대조 일치·불일치·일부 미확인·확인 실패)을 검증한다.

## 남은 한계

- 실 토스증권 웹소켓·주문 API 서버와의 종단 간 확인은 주인 실측 영역(분류 B)이며, 저장소 자동 테스트는 로컬 목 HTTP·웹소켓 서버로 제품 조립 경로를 검증한다.
- 앱 재시작 이전의 제출 응답 중 `audit_log`에 준비 기록만 남고 브로커 주문 번호가 영속 표에 없는 과거 미종결 건은 `LocalSubmissionResult::Unknown`으로 대조되어 보수적으로 불일치 여부를 점검한다.
