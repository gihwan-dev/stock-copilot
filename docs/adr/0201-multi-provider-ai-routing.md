# 멀티 프로바이더 AI 모델 라우팅 (Claude · GPT/Codex · Antigravity)

## 배경

기존 AI 실행 경로는 `application::AiModelChoice`가 `Opus | Sonnet | Haiku` 3종에만 닫혀 있고, 조립 루트(`apps/desktop/src-tauri/src/main.rs`)도 `ProductClaude` 단일 어댑터에 고정되어 있었다. 사용자가 작업별로 GPT(Codex CLI)와 Antigravity(`agy` CLI) 모델을 선택할 수 있도록 공통 설정·저장소·라우팅 계층과 실행 어댑터를 통합한다.

## 결정

1. **하위 호환 모델 열거형 확장 (`AiModelChoice` + `AiProviderKind`)**:
   - `application::AiModelChoice`에 `GptSol`(`gpt-6.1-sol`), `GptLuna`(`gpt-6-luna`), `GeminiNeon`(`gemini-4-neon`)을 추가하고 `AiModelChoice::provider()`로 `AiProviderKind`(`Claude | Codex | Antigravity`)를 파생한다.
   - 기존 `AiPreferences` 기본값(`Opus`/`Sonnet`/`Haiku`), `get_ai_settings` 응답 구조, SQLite `ai_preferences` 페이로드 형식(`task:<task>:<model>:<effort>`)을 유지해 DB 마이그레이션 없이 하위 호환을 보장한다.
2. **런타임 라우터 (`RoutedAi`) 및 조립 루트 통합**:
   - `src-tauri::ai_runtime`에 `RoutedAi<C, G, A, R>`와 `RoutedStream<C, G, A>`를 도입하고 `AiProvider`·`AttachableAi`를 구현한다.
   - `task_models::provider_for`가 작업별 설정(또는 채팅에서 명시한 모델 접두사 `gpt-`/`gemini-`)으로 실행 제공자를 결정하고, 공유 분석 MCP 서버(`McpAttachedAi`) 아래에서 해당 어댑터로 위임한다.
   - 조립 루트(`apps/desktop/src-tauri/src/main.rs`)에서 `ProductClaude`, `ProductCodex`, `ProductAntigravity`를 각각 `AiAvailability`로 감싸 `ProductRouter`에 연결한다. `product_self_check`는 `claude_installed` 플래그로 기존 Claude 설치 상태를 독립적으로 보고한다.
3. **GPT (Codex CLI) 어댑터 연동**:
   - 기존 `crates/adapters/ai-codex`에 `CodexMcpAttachment`·`CodexSpawnedPidNotice`·`run_attached`/`resume_attached`/`verify_isolation_attached`와 요청별 `model`/`effort` 전달, 선택적 `with_codex_home`(`STOCK_COPILOT_CODEX_HOME`)을 추가했다.
   - 실행 시 `mcp-bridge --socket <run-socket>`와 `STOCK_MCP_TOKEN`을 실행별 MCP 서버에 연결하고, `enabled_tools`로 카탈로그의 분석 도구만 노출한다. `OPENAI_API_KEY`/`CODEX_API_KEY`가 환경에 있으면 기존 격리 정책대로 실행을 거부한다.
4. **Antigravity (`agy` CLI) 어댑터 연동**:
   - 새 워크스페이스 크레이트를 추가하지 않고(`workspace_layout_tests` 23개 고정, `arch_check::source::composition` 규칙 준수) `apps/desktop/src-tauri/src/antigravity.rs`에 `AntigravityProvider`를 구현했다.
   - `agy -p <prompt> --output-format json --model <model>` 헤드리스 모드로 실행하며, 2026-11 Google AI Forum 약관 안내(소비자 OAuth 래핑 시 403 정지)와 CLI 1.5.17+ `--agent` 4배 할당량 소모를 회피하기 위해 **`GEMINI_API_KEY` 환경 변수가 설정된 경우에만 활성화**하고 `--agent` 플래그를 절대 전달하지 않는다.
