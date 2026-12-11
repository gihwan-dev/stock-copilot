# ADR 초안: 스키마를 붙인 실행에서만 CLI의 StructuredOutput 도구를 격리 검사에 허용한다

- 상태: 제안
- 날짜: 2026-12-11
- 결정한 사람: 주인 방침(과도한 보안 차단 없이 AI에 정보가 전달되게, 항목 227), 실측은 코디네이터
- 관련: `crates/adapters/ai-claude-code/src/isolation.rs`(`IsolationExpectation`, `tools_match`, `evaluate_active_init_recheck`), `provider.rs`(`expectation_for_spec`, `briefing_schema_for`), `decoder.rs`(`handle_tool_use`, `handle_user_block`), 앱 `ai_runtime/cli_versions.rs`(`CliVersionGate::blocked_cause`, `start_block_mark`), `platform/scheduled_ports.rs`(`BriefingPort`), `platform/briefing_failure.rs`(`briefing_failure_event_after_gate`, `record_briefing_failure_after_gate_for`), `ai_runtime/cli_versions.rs`(`GateBlock`), 시험 `crates/adapters/ai-claude-code/tests/structured_output_tool.rs`
- 바꾸지 않는 것: 수집·분석 실행의 명령 인자(`--tools`, `--allowedTools`, `--json-schema`), 다른 격리 항목(MCP 서버, 플러그인, 스킬, 권한 방식, API 키 출처, CLI 버전), 채팅·예열 실행의 기대 도구, 게이트의 검증 순서와 장부

## 맥락

12-09부터 예약 브리핑(`morning_briefing`·`closing_review`·`pre_us_market_check`)이 모두 `execution-failed:briefing_failed`로 끝났고, 0.5.32부터는 그 직전마다 `cli-version-gate-claude result=failed reason=rejected=Tools`가 남았다.

앱이 쓰는 claude CLI는 12-07에 2.1.337로 바뀌었다. 이 판은 `--json-schema`를 주면 init 줄의 `tools`에 `StructuredOutput`을 더한다. 같은 플래그로 실측한 init `tools`:

- `--json-schema` 있음: `["StructuredOutput","WebSearch"]` (`mcp_servers: []`, `claude_code_version: 2.1.337`)
- `--json-schema` 없음: `["WebSearch"]`

격리 검사는 init `tools`가 기대 집합과 정확히 같아야 통과했다. 수집 실행은 앱 설정으로 늘 수집 스키마를 붙이고, 브리핑 분석 실행(`ReplyShape::BriefingDigest`)도 브리핑 스키마를 붙인다. 그래서 둘 다 `Tools`로 거부됐다. 게이트는 분석 탐지(채팅, 스키마 없음)를 통과한 뒤 수집 탐지에서 막혀 모든 AI 실행을 막았다. 0.5.32 이전에는 게이트 기록이 없어 실행마다 하는 init 검사에서 같은 거부가 났다. 스키마를 붙이지 않는 대시보드·조사 분석 실행은 계속 정상이었다.

스트림에서는 같은 판이 응답 끝에 다음을 낸다(실측, 필요한 필드만):

- assistant: `{"type":"tool_use","name":"StructuredOutput","id":"toolu_…","input":{"a":"ok"}}`
- user: `{"type":"tool_result","tool_use_id":"toolu_…","content":"Structured output provided successfully"}` (`is_error` 없음)
- result: `{"type":"result","subtype":"success","is_error":false,"structured_output":{"a":"ok"}}`

예약 브리핑이 게이트 거부로 시작조차 못 하면 진단 줄 `briefing-failure`는 `provider_unavailable:start_unavailable`로만 남아 원인이 보이지 않았다. 설치된 0.5.32에는 그 줄 자체(PR #100)가 없었다.

## 결정

1. `IsolationExpectation`에 `StructuredOutputTool`(`Refused`·`Allowed`)을 둔다. 기본은 `Refused`이고 `with_structured_output()`으로만 켠다.
2. 제공자는 실행마다 `expectation_for_spec`으로 기대값을 만든다. 실제로 `--json-schema`를 붙이는 실행에서만 허용을 켠다: 수집 스키마가 설정된 수집 실행, 브리핑 스키마가 설정된 `BriefingDigest` 분석 실행. 채팅·예열·스키마 없는 실행은 `Refused` 그대로다.
3. 허용될 때 init 검사는 관찰한 `tools`에서 `StructuredOutput` 하나만 빼고 기대 집합과 정확히 비교한다. 이 도구를 싣지 않는 옛 CLI도 그대로 통과한다. 다른 도구가 더 있거나, 도구가 중복되거나, MCP 도구가 빠지면 계속 `Tools`로 거부한다. 실행 중 재검사도 같은 규칙을 쓴다.
4. 허용될 때 디코더는 `StructuredOutput` tool_use를 도구 호출 이벤트로 내보내지 않고 id만 열린 호출로 기억한다. 같은 id의 tool_result가 오면 그 호출을 닫고 흡수한다. 닫힌 id에 tool_result가 다시 오면 `UnexpectedToolResult`, 열린 id에 tool_use가 다시 오면 `DuplicateToolCallId`다. 닫히지 않은 호출이 남은 채 result가 성공으로 오거나 스트림이 끝나면 다른 도구와 같이 `UnclosedToolCall`이다. result가 실패면 열린 호출을 버린다.
   - `is_error: true`인 tool_result(스키마 불일치로 CLI가 다시 시도할 때)도 흡수한다. 최종 성패와 응답은 result 줄로만 판단한다: 성공 result의 `structured_output`을 응답으로 읽고, 실패 result면 구조화 응답이 없다.
   - 응답은 tool_use의 `input`이 아니라 result의 `structured_output`에서 읽는다. 둘이 달라도 result 쪽이 쓰인다.
   - 허용되지 않은 실행의 `StructuredOutput`과 다른 내장 도구는 `IsolationRegressed(Tools)`로 거부한다.
5. 게이트가 실행 시작을 막으면 막은 원인(`CliVersionGate::blocked_cause`, `GateBlock`)을 프로세스 전체 순번 표식(`start_block_mark`)에 남긴다. 원인은 격리 거부(`Rejected(<격리 원인>)`), 탐지 실행 실패(`ProbeFailed`), 버전 확인 불가(`VersionUnknown`), 검증 장부 오류(`Storage`)로 구분한다. 예약 브리핑은 실행 전후 표식을 비교해, 그 사이 거부가 있었고 진단이 시작 단계 실패(`ProviderUnavailable(Start)`)면 진단 줄 사유를 `isolation_rejected:<코드>`로 적는다. 코드는 격리 원인 코드(예: `tools`, `cli_version`)이거나 `probe_failed`, `version_unknown`, `version_storage`다(예: `morning_briefing:isolation_rejected:tools`). 다른 진단과 저장되는 브리핑 실패 분류는 바꾸지 않는다.

## 보안 판단

`StructuredOutput`은 CLI가 `--json-schema`에 맞춘 최종 응답을 돌려주는 내부 도구다. 읽기 전용이고 외부 세계에 닿지 않으며, 입력이 곧 최종 JSON이다. 파일·셸·웹·MCP 등 다른 도구를 여는 것이 아니고, 허용은 앱이 스스로 스키마를 붙인 실행에만 켠다. 그래서 격리를 약하게 하는 것이 아니라 CLI 변화에 기대값을 맞추는 것으로 본다. AI는 여전히 확률과 근거만 내며, 주문 전송 경로와 무관하다.

## 버린 대안

- **`StructuredOutput`을 모든 실행에서 허용한다**: 스키마 없는 실행에서 이 도구가 보이면 CLI 설정이 앱 의도와 다르다는 신호인데 그것을 놓친다.
- **`--json-schema`를 빼고 글 응답만 읽는다**: 브리핑과 수집의 형식 강제가 약해져 형식 거부와 재시도가 늘어난다.
- **기대 도구 집합에 `StructuredOutput`을 필수로 넣는다**: 이 도구를 싣지 않는 옛 CLI에서 다시 거부된다.
- **게이트에 막힌 실행을 오류 대신 거부 이벤트 스트림으로 돌려준다**: 진단은 정확해지지만 시작 거부를 오류로 기대하는 기존 시험과 다른 호출자의 동작이 바뀐다.
- **실행 범위별 기록(`tokio::task_local`)으로 원인을 넘긴다**: 금지 타입(`RefCell`)을 쓰게 되고, 검사 끄기 없이 쓸 방법이 없다.

## 남은 위험

- 게이트 거부 표식은 실행별이 아니라 프로세스 전체 값이다. 브리핑이 도는 동안 같은 앱의 다른 실행(채팅, 조사, 다른 제공자)이 게이트에 막히면, 브리핑 자신의 시작 실패가 다른 이유(예: 실행 파일 기동 실패, MCP 연결 실패)였어도 그 다른 실행의 거부 원인이 브리핑 사유로 적힐 수 있다. 반대로 같은 구간에 거부가 여러 번 나면 마지막 원인만 남는다. 진단 줄에만 영향이 있고 저장되는 실패 분류와 동작은 바뀌지 않는다.
- 표식이 예약 브리핑 작업까지 이어지는 연결(`scheduled_ports.rs`)은 조립 시험 없이 단위 시험(게이트 표식, 사유 변환)으로만 확인했다.
- CLI가 다른 내부 도구를 init에 더 싣기 시작하면 다시 `Tools`로 거부된다. 의도한 실패 방식이며, 이때는 실측 뒤 같은 방식으로 판단한다.
- 설치된 앱은 이 변경이 담긴 판을 받아야 풀린다.
