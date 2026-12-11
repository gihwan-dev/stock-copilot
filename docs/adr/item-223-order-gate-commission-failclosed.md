# ADR 초안: 주문 확인의 수수료율 조회 실패는 확인을 멈춘다

- 상태: 제안
- 날짜: 2026-12-11
- 결정한 사람: 주인 결정(항목 223, 항목 201 리뷰에서 나온 후속)
- 관련: `crates/application/src/order_gate.rs`(`fetch_side_facts`), 앱 `ipc/order_approval.rs`(`map_error`), 화면 `features/signal/ui/OutcomeNotice.tsx`, 항목 201 ADR 초안(`item-201-toss-call-breaker.md`)의 연결 차단기
- 바꾸지 않는 것: 주문 확인 오류의 화면 분류(재시도 가능), 안내 문구, 수수료를 쓰는 `domain` 계산

## 맥락

주문 확인(`ValidateOrderProposal`)은 수수료율을 `.ok()`로 읽어 조회가 실패하면 수수료 없이 매수 가능 금액과 비용을 계산했다. 항목 201이 토스 조회에 연결 차단기를 넣으면서, 연결이 끊긴 동안에는 수수료율 조회가 차단기 거절(`Unavailable`·`Network`)로 바로 실패한다. 그러면 수수료를 빼고 확인을 통과시킬 수 있다. 사람이 승인하는 주문 금액이 실제 비용보다 작게 보일 수 있다.

## 결정

1. `fetch_side_facts`는 수수료율 조회가 실패하면(연결 차단기 거절 포함) 수수료 없이 계속하지 않고 `OrderGateError::Broker`로 확인을 멈춘다. 매수·매도 모두 같다. 수수료율은 다른 계좌 조회보다 먼저 읽으므로, 실패하면 매수 가능 금액·주의 종목·매도 가능 수량은 읽지 않는다.
2. 화면은 기존대로 주문 확인 오류를 재시도 가능(`IpcErrorKind::Retryable`)으로 받아 신호 카드에 "주문하지 못했어요. 잠시 뒤에 다시 해 주세요."를 띄운다. 새 문구·새 상태는 더하지 않는다(P-1~P-10).
3. 기존 시험 준비 코드 두 곳(`testkit-ports/tests/order_gate.rs`, `order_gate_paths.rs`)이 수수료 조회를 일부러 실패로 두고 확인 통과를 기대했으므로, 기본 수수료 응답을 성공(0.015%)으로 바꾼다. 이 변경은 승인 묶음 `harness/test-diff/bundles/ITEM-223.toml`로 받는다. 실패 경로는 새 시험(매수·매도 확인 중단, 차단 거절, IPC 재시도 분류, 안내 문구)이 지킨다.
4. 주문 확인이 아닌 수수료 `.ok()`는 그대로 둔다: 신호 카드의 현재 제안(`main.rs` `StoredCurrentProposals`), 추정 재료(`estimate_flow.rs`), 신호 판정(`signal_flow.rs`). 미확정 결과 다시 확인(`retry-unknown`)은 주문 확인을 거치지 않아 이 결정과 무관하다.

## 버린 대안

- **수수료 없이 계속하고 화면에 수수료 미반영을 표시한다**: 사용자 절차와 화면 상태가 늘고(P-1), 비용이 빠진 금액으로 승인할 수 있다.
- **마지막으로 읽은 수수료율을 저장해 쓴다**: 수수료율이 바뀐 뒤에도 옛 값으로 확인할 수 있고, 저장 경로가 새로 생긴다.
- **`SideFacts.commission_rate`를 `Option`이 아닌 값으로 바꾼다**: `domain` 검증과 수집 사실(`OrderGateCollectedFacts`)의 형이 함께 바뀌어 변경 범위가 커진다. 이번에는 확인 경로만 막는다.
