# ADR 0229: 어댑터가 큰 도구 결과 줄을 받아 본문을 잘라 보관하고, 실행 도중 격리 퇴행을 안전 점검 실패로 가른다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 주인 지시(채팅 실패 조사 보고의 수정안 1-나·4 구현), 메인 봇(stock copilot, 주인 위임)의 과제 지시
- 관련 작업: `gihwan-dev/chat-stream-guard`, ADR 0227
- 반영한 코드: `crates/adapters/ai-claude-code/src/process.rs`(`MAX_TOOL_RESULT_LINE_BYTES`, `read_bounded_line`), `crates/adapters/ai-claude-code/src/decoder.rs`(`decode_oversized_line`), `crates/adapters/ai-claude-code/src/parse.rs`(`render_tool_result_content`), `crates/application/src/send_chat_message.rs`(`map_driven_stream_error`)

## 맥락

ADR 0227로 앱 MCP 도구 결과는 AI CLI 한 줄 65,536바이트 안에 들어간다. 그래도 다른 도구나 예상하지 못한 결과가 그 상한을 넘으면 어댑터는 턴 전체를 응답 형식 오류로 끝낸다. 도구 결과는 AI가 이미 받은 자료이고, 앱은 기록과 수치 확인용으로만 보관한다.

실행 도중 CLI가 다시 보낸 초기화에서 도구나 MCP 서버가 늘어나면(격리 퇴행) 어댑터는 실행을 멈춘다. 그러나 채팅 턴은 이것을 일반 응답 불일치로 분류했다. 화면은 "다시 물어봐 주세요"를 보였고, 같은 질문 다시 보내기도 제안했다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 줄 읽기 상한을 1MiB(`MAX_TOOL_RESULT_LINE_BYTES`)로 올린다. 65,536바이트를 넘는 줄은 격리 확인이 끝난 뒤의 `type: "user"` 줄(도구 결과)일 때만 해석한다. 그 밖의 큰 줄, JSON이 깨진 큰 줄, 격리 확인 전의 큰 줄은 전과 같이 `LineTooLong`으로 막는다 | 도구 결과 한 건 때문에 턴 전체를 잃지 않는다. 모델 출력과 시스템 줄의 상한은 그대로다 | 모든 줄의 상한 올리기, 줄을 건너뛰고 계속하기(열린 도구 호출이 닫히지 않는다) |
| 도구 결과 본문은 65,536바이트 안에서 글자 경계로 잘라 보관한다 | `UntrustedText` 상한이고, 이전에 받을 수 있던 결과는 모두 이 안이라 기존 동작이 바뀌지 않는다 | 결과 버리기(수치 확인 근거를 잃는다) |
| `LineTooLong`의 바이트 수는 줄바꿈을 포함한 줄 길이다 | 읽기 단계에서 잰 값(ADR 0227)과 같은 뜻으로 진단 기록에 남는다 | |
| 채팅 턴이 스트림 오류로 끝날 때, 어댑터가 알린 실패 종류가 `IsolationRegressed`면 `ChatFailureReason::IsolationNotVerified`로 끝낸다. 어댑터의 오류 값(`InvalidResponse(Validation)`)과 다른 실행 경로는 바꾸지 않는다 | 안전 점검 실패 안내를 보이고, 다시 보내기를 제안하지 않는다. 변경을 응용 계층 한 곳으로 줄인다 | 어댑터 오류 형식에 격리 변형 더하기(모든 실행 경로의 분류가 바뀐다), `IsolationRejected(원인)`(실패 종류에 원인이 없다) |

자동 재시도는 넣지 않는다.

### 검증

- `crates/adapters/ai-claude-code/tests/oversized_tool_result.rs`: 큰 도구 결과 줄을 받아 글자 경계에서 자르는지, 다른 큰 줄과 1MiB 초과 줄과 격리 확인 전 줄은 막는지 본다.
- `crates/adapters/ai-claude-code/tests/isolation_regression_kind.rs`: 두 번째 초기화의 도구가 늘면 실패 종류가 격리 퇴행인지 본다.
- `crates/testkit-ports/tests/chat_isolation_regression.rs`: 실행 도중 격리 퇴행은 `IsolationNotVerified`로, 다른 실패는 기존 사유로 끝나는지 본다.
- 기존 테스트(`adapter_ai02.rs`의 큰 줄 실패, `event_model.rs`의 `LineTooLong`, `stream_failure_kind.rs`)는 기대값을 바꾸지 않고 통과한다.

## 남은 한계

- 1MiB를 넘는 도구 결과는 여전히 턴을 끝낸다.
- 잘린 뒷부분은 앱이 보관하는 도구 기록에 남지 않는다. AI는 CLI에서 결과 전체를 받는다.
