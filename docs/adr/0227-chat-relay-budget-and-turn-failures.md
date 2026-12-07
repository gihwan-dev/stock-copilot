# ADR 0227: 도구 결과를 AI CLI 한 줄 상한 안에 맞추고, 채팅 턴 실패를 사유째 남기고 보여 준다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 주인 지시(채팅 실패 조사 보고의 수정안 구현, 실패한 답 옆 "같은 질문 다시 보내기" 단추), 메인 봇(stock copilot, 주인 위임)의 과제 지시
- 관련 작업: `gihwan-dev/chat-relay-budget`
- 반영한 코드: `crates/mcp-server/src/pagination.rs`(`ResponseBudget`), `crates/mcp-server/src/tools.rs`, `crates/mcp-server/src/catalog.rs`, `crates/mcp-server/src/catalog/article.rs`, `crates/mcp-server/src/catalog/market.rs`, `crates/mcp-server/src/catalog/news.rs`, `apps/desktop/src-tauri/src/mcp_catalog.rs`, `apps/desktop/src-tauri/src/main.rs`, `crates/adapters/ai-claude-code/src/provider.rs`, `crates/adapters/ai-claude-code/src/process.rs`, `crates/application/src/chat_diagnostics.rs`, `crates/application/src/send_chat_message.rs`, `apps/desktop/src-tauri/src/diagnostics_log.rs`, `apps/desktop/src-tauri/src/ipc/chat_dto.rs`, `apps/desktop/src/shared/ipc/chat-codes.ts`, `apps/desktop/src/shared/ipc/chat-types.ts`, `apps/desktop/src/shared/ipc/chat-turn-schema.ts`, `apps/desktop/src/features/chat/messages.ts`, `apps/desktop/src/features/chat/ui/labels.ts`, `apps/desktop/src/features/chat/model/transcript.ts`, `apps/desktop/src/features/chat/model/view.ts`, `apps/desktop/src/features/chat/ui/ChatResend.tsx`

## 맥락

채팅에서 "석 달 주가 흐름" 같은 질문이 "답을 만들지 못했어요"로 끝났다. 앱 MCP 도구는 응답을 글자 30,000자로만 제한했다. 그런데 AI CLI는 도구 결과 한 건을 stream-json 한 줄에 세 번 싣는다(이스케이프한 글 두 벌과 `structuredContent`). 앱의 줄 읽기 상한 65,536바이트를 넘으면 어댑터는 응답 형식 오류로 턴을 끝냈다. 실패는 진단 기록에 남지 않았다. 화면은 응답의 `failure_reason`과 기록의 실패 사유를 버리고 일반 문구만 보였다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| MCP 응답 상한을 `ResponseBudget::RelayedLine(65,536)`으로 잰다. 비용은 `2 × JSON 이스케이프 바이트 + 렌더 바이트 + 예약 4,096바이트`이고, 기존 30,000자 상한도 함께 지킨다. 페이지 도구는 상한 안에서 다음 페이지로 넘기고, 비페이지 도구는 `response_too_large` 도구 오류를 돌려 턴을 이어 간다 | 한글은 UTF-8 3바이트, 이스케이프로 더 커진다. 글자 수로는 줄 상한을 보장할 수 없다 | 줄 읽기 상한만 키우기(도구 결과가 길수록 다시 넘는다), 상한 초과 시 턴 실패 |
| 앱 카탈로그의 상한은 `ANALYSIS_RESPONSE_BUDGET`(`AI_CLI_RELAY`)로 정하고 커서 저장소에서 레지스트리와 기사 본문 상한(5,000자)이 물려받는다. 계약 테스트가 상한이 `MAX_STREAM_LINE_BYTES`와 같고, 받아들인 가장 큰 페이지의 CLI 줄이 65,536바이트 안임을 확인한다 | 두 상한이 서로 모르고 바뀌어 다시 어긋나지 않게 한다 | 문서로만 맞추기 |
| 차트·뉴스·공시 도구 설명에 기본 기간(60일 ≈ 석 달)과 `next_cursor`로 이어 받기를 적는다. 기본 60일 캔들은 최대 60건이라 기본 50건 페이지와 나머지(최대 10건) 페이지로 온다 | 상한을 낮춰 한 번에 받는 자료가 줄었다 | 기본 건수 늘리기 |
| 어댑터는 읽지 못한 줄을 `StreamFailure`(줄 초과, JSON 깨짐, 형태·값 오류, 순서 오류, 사전 점검 불일치, 응답 없음 등)로 분류하고, 초과 줄은 줄 끝까지 읽어 전체 바이트 수를 잰다(최대 16MiB). 응용 계층은 실패한 턴을 `diagnostics.log`에 한 줄(`chat-turn result=failed reason=… stream=… line_bytes=… last_tool="…"`)로 남긴다 | 다음 실패의 원인을 바로 가른다. 본문, 계좌 값, 키는 남기지 않는다 | 원문 줄 일부 남기기 |
| 턴 응답의 `failure_reason`과 저장된 기록 항목의 실패 사유(`failure_reason`, 실패 상태일 때만)를 화면이 쓴다 | 로그인·연결처럼 사유별 안내가 있는데 일반 문구로 덮였다 | |
| 마지막 교환이 이번 실행에서 실패·중단됐고 사유가 다시 보내 고칠 수 있는 것(응답 형식, 저장, 바쁨, 사유 없음, 중단)이면 "같은 질문 다시 보내기" 단추를 보인다. 누르면 같은 질문과 인용을 새 턴으로 보낸다. 답을 쓰는 중이면 비활성이다. 실패한 턴에서 앱을 바꾸는 도구(`chatChangeTopics`: 논거 노트 변경·확률 추정 기록·관심 종목 추가·삭제, 일정·성향·주문 설정 변경, 신호 건너뛰기, 백업·내보내기 등)가 성공했으면 단추 대신 다시 보내면 되풀이된다는 안내를 보인다. 그런 도구가 시작만 되고 성공 이벤트가 없으면(끝 이벤트 없음, 실패) 서버 쪽 쓰기가 이미 끝났을 수 있으므로 단추 대신 먼저 확인하라는 안내를 보인다. 로그인·연결·격리 같은 사유는 기존 안내를 우선한다 | 주인 결정이다. 사용자가 누를 때만 보낸다 | 자동 재시도(같은 쓰기가 되풀이될 수 있다) |

### 검증

- `crates/mcp-server/tests/relayed_budget.rs`, `crates/mcp-server/src/tools/budget_tests.rs`, `apps/desktop/src-tauri/src/mcp_catalog/tests.rs`의 계약 테스트
- `crates/adapters/ai-claude-code/tests/stream_failure_kind.rs`, `crates/testkit-ports/tests/chat_failure_diagnostics.rs`, `apps/desktop/src-tauri/src/diagnostics_log/tests.rs`
- `apps/desktop/src/shared/ipc/chat-failure-reason.test.ts`, `apps/desktop/src/shared/ipc/chat-change-topics.test.ts`, `apps/desktop/src/features/chat/model/resend.test.ts`, `apps/desktop/src/features/chat/model/resend-unsure.test.ts`, `apps/desktop/tests/chat-resend.test.mjs`

## 남은 한계

- 다시 불러온 기록의 실패한 턴에는 단추를 보이지 않는다. 기록에는 그 턴에서 쓰기 도구가 성공했는지 남지 않는다.
- 어댑터가 더 큰 도구 결과 줄을 받아 본문을 잘라 보관하는 방어선과, 실행 도중 격리 퇴행을 안전 점검 실패로 분류하는 일은 다음 PR에서 한다.
