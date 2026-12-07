# ADR 0235: Antigravity(Gemini) 3종 모델과 전 작업 개방 및 로그인 CLI 연동

- 상태: 확정
- 날짜: 2026-12-07
- 관련 작업: 항목 122 (ADR 0201·0202 후속)

## 배경

ADR 0202는 `agy` 1.5.21 실측 당시 분석 실행에 앱 MCP 서버를 안전하게 붙이는 경로가 확인되지 않았고 `GEMINI_API_KEY`를 요구하던 제약 때문에 Antigravity를 웹 수집 전용·`Gemini Neon` 1종으로 제한했다. 이후 `agy 1.5.25` 실측에서 작업 폴더 로컬 플러그인 기반 MCP 연결과 로그인된 `agy` CLI 헤드리스 실행 계약이 확증되었고, 사용자 요청에 따라 Gemini 모델 3종(`Gemini Neon`, `Gemini Carbon`, `Gemini Hydrogen`)을 채팅·확률 추정·심층 연구·브리핑·뉴스 요약·웹 수집 전 작업에 개방한다.

함께 `task_models::tuned()`가 새 `RunSpec`을 만들 때 `reply_shape()`를 복사하지 않아 사용자 지정 모델로 브리핑을 돌릴 때 `ReplyShape::BriefingDigest`가 유실되던 잠복 결함도 수정한다.

## 실측 (`agy 1.5.25`, 2026-12-07)

| 항목 | 실측 결과 |
|---|---|
| 로그인 CLI 실행 | `GEMINI_API_KEY` 없이 로그인된 `agy` CLI로 `stream-json` 헤드리스 실행과 `--version`·`init` 점검이 통과한다 |
| 로컬 플러그인 MCP 발견 | `.agents/mcp_config.json` 단독 파일은 읽지 않는다. 작업 폴더(`work_dir`) 아래 `.agents/plugins/stock/plugin.json`(`{"name":"stock"}`)과 `.agents/plugins/stock/mcp_config.json` 두 파일이 있어야 `mcp-bridge`를 기동한다 |
| 네임스페이스 서버명과 권한 | 플러그인 `stock` 아래 서버 `stock`의 네임스페이스 이름은 `stock_stock`이다. `deny`가 `allow`보다 우선하므로 `ANALYSIS_SETTINGS`에서 `deny`의 `"mcp(*)"`를 빼고 `allow: ["mcp(stock_stock/*)"]`만 두면 앱 MCP 도구만 자동 실행되고 `~/.gemini` 전역 타 MCP 서버와 로컬 명령·파일·URL 도구는 `request-review`에서 거부된다 |
| 토큰 상속과 부모 PID | `STOCK_MCP_TOKEN`을 `agy` 프로세스 환경 변수로 넘기면 `mcp-bridge` 자식으로 그대로 상속되며 디스크에 쓰지 않아도 된다. `mcp-bridge`의 `ppid`는 `agy` 프로세스 `pid`와 일치하므로 `mcp-server/src/peer.rs`의 부모 PID 검증을 수정 없이 통과한다 |
| 모델·강도 CLI 인자 | `--model <base_model>`과 `--effort <low\|medium\|high\|xhigh>`를 분리해 전달할 수 있다. `gemini-4-neon`·`gemini-4-hydrogen`은 `xhigh`를 지원하지만 `gemini-4-carbon`은 `xhigh`·`max`가 없어 오류가 나므로 `high`로 클램프해야 한다 |
| 실시간 스트림 모양 | MCP 호출은 `step_update`(`step_type: "tool"`, `tool_name: "call_mcp_tool"`, `tool_info.parameters.{ServerName,ToolName,Arguments}`, `ACTIVE -> DONE/ERROR`), 응답 텍스트는 `step_update`(`step_type: "agent_response"`, `state: "ACTIVE"`, `text_delta`) 여러 번 뒤 `DONE`, 마지막으로 `result`(`status: "SUCCESS"`, `response`) 순으로 온다 |

## 결정

1. **Gemini 모델 3종 추가와 전 작업 개방**
   - `AiModelChoice`에 `GeminiCarbon`(`gemini-4-carbon`), `GeminiHydrogen`(`gemini-4-hydrogen`)을 추가해 총 8종으로 확장한다.
   - `AiModelChoice::fit_for`는 8종 모델 × 6종 작업(`AiTask::ALL`) 모두 `TaskModelFit::Allowed`를 돌려준다. `store-sqlite` 직렬화(`"gemini-carbon"`, `"gemini-hydrogen"`), `UiAiModel`, `task_models.rs`, `app_set_task_model` 스키마 `one_of`도 8종으로 맞춘다.
   - 프런트엔드 표시 라벨은 단순함 원칙(P-9)에 따라 내부 장치명(`Antigravity`)을 뺀 `"Gemini Neon"`, `"Gemini Carbon"`, `"Gemini Hydrogen"`으로 통일한다.
2. **로그인된 `agy` CLI 기본 사용 (`GEMINI_API_KEY` 미필수화)**
   - `GEMINI_API_KEY`가 없거나 비어 있어도 `AntigravityProvider` 실행과 `probe`가 정상 동작한다. 환경에 비어 있지 않은 키가 있으면 함께 전달한다.
   - `main.rs`의 `routed_ai`는 `antigravity_provider.is_some()`이면 AI 런타임을 활성화하고, `AntigravityConfig`에 `BridgeLocation`과 카탈로그의 허용 분석 도구 집합을 연결한다.
   - 더 이상 발생하지 않는 `WebModelCheck::NeedsKey`·`UiWebModel::NeedsKey` 및 상태 화면 키 요구 문구를 제거한다.
3. **분석 실행 MCP 연결·격리·채팅 규칙**
   - `run_with_mcp`·`resume_with_mcp`·`verify_with_mcp`는 실행별 임시 `work_dir`(`0o700`)에 `.agents/plugins/stock/plugin.json`과 `.agents/plugins/stock/mcp_config.json`(`0o600`, `create_new(true)`)을 만들고 `STOCK_MCP_TOKEN`을 환경 변수로만 전달하며, `spawn()` 직후 `ParentPidBinder`로 `agy` 자식 PID를 바인딩한다.
   - `RunPurpose::Chat` 실행에서는 `work_dir/.agents/rules/AGENTS.md`(`0o600`, `create_new(true)`)에 `CHAT_SYSTEM_PROMPT`를 기록하고, `resume_with_mcp`는 `<conversation_history>`와 `chat_answer_mode` 태그로 이어 하기 프롬프트를 조립한다.
   - `verify_isolation(RunKind::Analysis)`와 `verify_with_mcp`는 `ANALYSIS_SETTINGS`로 `init`을 검증한다. 비연결 `run(Analysis)`·`resume`·연결 `run_with_mcp(Collection)`은 계속 거부한다.
4. **분석 실시간 스트리밍과 사후 격리 판정**
   - 분석 실행은 `init` 통과 즉시 `AiEvent::IsolationChecked(IsolationCheck::Passed)`를 방출한다.
   - `call_mcp_tool` 중 `ServerName == "stock_stock"`이고 명시적으로 등록된 허용 분석 도구(`analysis_tools` 비어 있으면 닫힌 실패 + `check_analysis_tool`)에 속하는 호출만 `AiEvent::ToolCall { server: "stock", tool: <ToolName>, ... }` (`Running -> Succeeded / Failed`)로 변환한다. `step_index`가 누락된 이벤트도 `(server, tool)`의 마지막 미종결 호출과 매칭하고, 비정상 종료 시 열린 도구는 `ToolStatus::Failed`로 마감한다.
   - 분석 실행에서 내장 `search_web`·`read_url_content`는 호출되더라도 무시해 `SendChatMessage`가 `WebSearch` 이벤트로 중단되지 않게 한다.
   - 외래 MCP 서버(`ServerName != "stock_stock"`), 허용 밖 도구 이름, 로컬 금지 도구(`run_command` 등), 하위 에이전트 단계가 `DONE`으로 완료되면 즉시 프로세스 그룹을 KILL하고 열린 도구를 실패 마감한 뒤 `IsolationChecked(Rejected(Tools))`를 방출하고 실패로 닫는다. `request-review`에 막혀 `ERROR`로 끝난 시도는 허용한다.
   - `agent_response` `ACTIVE`의 `text_delta`를 실시간 방출하고, `text_delta`가 이미 나갔다면 마지막 `result.response`를 중복 방출하지 않는다. `text_delta`가 없던 짧은·모의 응답일 때만 `result.response`를 방출한다. `result` 이벤트 없이 EOF가 오면 부분 `text_delta`가 있더라도 미완결 실패로 닫고, 허용된 `stock_stock` 도구 호출이 정상 완료된 뒤 `status: "SUCCESS"` 빈 `response`로 끝나는 도구 전용 턴은 정상 종료로 허용한다.
   - 수집 실행(`RunKind::Collection`)은 기존 버퍼링 판정 경로와 `COLLECTION_SETTINGS`를 그대로 유지한다.
5. **강도 인자와 브리핑 `ReplyShape` 보존**
   - `effort_arg`는 `Default`일 때 `--effort`를 생략하고, `gemini-4-carbon`의 `XHigh | Max`는 `"high"`로 클램프하며, 그 외 모델은 `low`/`medium`/`high`/`xhigh`로 전달한다.
   - `task_models::tuned()`는 `.with_reply_shape(spec.reply_shape())`를 유지해 구조화 브리핑(`ReplyShape::BriefingDigest`)이 사용자 모델 선택 시 유실되지 않게 한다.
6. **전 작업 사전 점검 확장**
   - `WebModelGate`는 `CollectionOnly` 래퍼를 제거해 `RunKind::Analysis`(`ANALYSIS_SETTINGS`)와 `RunKind::Collection`(`COLLECTION_SETTINGS`) 격리 프로브를 모두 검증한다(`CHECK_LIMIT = 78초`, `WEB_MODEL_WAIT_LIMIT = 82초`). `RoutedAi::verify_with_mcp`도 분석 작업에 Antigravity가 지정돼 있으면 `verify_isolation(RunKind::Analysis)`를 함께 확인한다.
   - `RoutedAi::check_web_model_at_start`는 수집뿐 아니라 어느 작업이든 Antigravity가 선택돼 있으면 사전 점검을 시작한다.
   - `RoutedAi::run_with_mcp`·`resume_with_mcp`도 Antigravity 경로에서 `WebModelGate`를 거쳐 점검 실패·재시도 상태를 일관되게 반영한다.
   - `AiSettingsIpcState::choose_task_model`은 수집 작업이거나 Antigravity 모델을 새로 고르거나 해제할 때 `WebModelBoard`를 초기화하고 `SelfCheckChanged`를 낸다.

## 버린 대안

| 대안 | 버린 이유 |
|---|---|
| `.agents/mcp_config.json` 단일 파일 생성 | `agy 1.5.25`가 읽지 않아 앱 MCP 서버가 발견되지 않는다 |
| `mcp_config.json`에 `STOCK_MCP_TOKEN`을 `env`로 기록 | 인증 토큰이 임시 디스크 파일에 남아 보안 원칙에 어긋난다 |
| `gemini-4-carbon`에도 `--effort xhigh` 전달 | `agy 1.5.25`에서 `gemini-4-carbon has no "xhigh" effort` 오류로 즉시 실패한다 |
| 분석 실행에도 수집과 동일한 종료 후 버퍼링 적용 | 채팅 화면에서 도구 진행 표시와 실시간 토큰 스트리밍이 막힌다 |
| `WebModelCheck::NeedsKey`를 상태 화면에 유지 | 로그인된 `agy` CLI로 API 키 없이 동작하므로 불필요한 경고 경로가 된다 |

## 남은 위험

- 분석 실행에서 `agy` 내장 `search_web`은 권한 거부 규칙으로 끌 수 없으므로, ADR 0202에서 지적한 웹 검색 노출 가능성은 사용자가 Antigravity 모델을 분석 작업에 선택할 때 감수하는 조건으로 남는다.
- 스트림 격리 검사는 외래 MCP나 금지 로컬 도구가 `DONE`으로 완료된 뒤 프로세스 그룹을 종료하는 사후 탐지다. 일차 방어는 `ANALYSIS_SETTINGS`의 `request-review`와 `deny` 규칙이다.
- `agy`는 `HOME` 아래 사용자 전역 설정과 스킬을 읽고 대화 기록을 남긴다.
