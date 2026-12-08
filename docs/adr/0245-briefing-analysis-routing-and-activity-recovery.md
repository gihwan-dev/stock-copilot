# ADR 0245: 브리핑 분석 라우팅 일관성, 다중 제공자 응답 파싱 및 작업 활동 복구 폴링

- 상태: 확정
- 날짜: 2026-12-08
- 관련 결정: ADR 0235 (Antigravity 전 작업 개방 후속)

## 배경

실사용 macOS 앱(`v0.5.28`)에서 Antigravity 모델을 브리핑에 연결한 환경에서 다음 문제가 연속으로 발생했다.

1. **`RoutedAi::resolve_attached`의 `RunKind::Analysis` 오차단**: `RoutedAi::run`은 `(AiProviderKind::Antigravity, RunKind::Analysis)` 요청을 `WebModelGate` 없이 통과시키지만, 실제 제품 분석 작업(`MorningBriefing`, `ClosingReview`, `PreUsMarketCheck`, `Chat`, `Estimate`, `DeepResearch`, `NewsSummary`)이 거치는 `McpAttachedAi` → `RoutedAi::run_with_mcp` → `RoutedAi::resolve_attached`는 `spec.kind()`를 보지 않고 무조건 `self.gate.checked(...)`를 기다렸다. 웹 수집 프로브가 차단(`Blocked`)되거나 재시도 대기(`Retrying`)·시간 초과(최대 82초)에 걸리면 브리핑 본문 분석까지 `ProviderUnavailable`("AI를 쓸 수 없어 건너뛰었어요")로 실패했다.
2. **다중 제공자 브리핑 JSON 추출 취약점**: Claude는 `--json-schema`로 순수 JSON을 강제하지만, Antigravity(Gemini)와 Codex(GPT)가 마크다운 코드 펜스(` ```json ... ``` `)나 중괄호(`{`, `}`)가 섞인 앞뒤 안내 문장과 함께 JSON 객체를 출력하면 단순 `find('{')..=rfind('}')` 추출이 깨져 `FormatRejected`로 거절될 수 있었다.
3. **브리핑 실패 직후 화면 갱신 누락**: `store-sqlite`의 `BriefingStore::save`는 이미 `ON CONFLICT(id_key) DO UPDATE`로 같은 날짜 실패 레코드의 최신 `finished_at`과 `BriefingFailure`를 갱신하지만, 실패 시 `DomainEvent::BriefingFinished`는 OS 알림("아침 브리핑 준비 완료") 오발송을 막기 위해 발행하지 않는다. 프런트 `useCoreEvent.ts`의 `jobs`(`JobActivityChanged`) 무효화 목록에 `queryKeys.briefings`가 빠져 있어 실패 직후 브리핑 화면이 이전 시각과 사유를 계속 표시할 수 있었다.
4. **작업 활동(`get_job_activity`) 일시 오류 시 폴링 영구 중단**: `activityRefreshMs(reply)`가 `reply.kind === "err"`(예: 10초 IPC 타임아웃)일 때 `0`을 반환해 폴링이 영구 중단되면서 `"새 브리핑 만드는 중"` 배지와 `"지금 업데이트"` 비활성 상태 복구가 지연될 수 있었다.

## 결정

1. **MCP 연결 분석 경로(`resolve_attached`)의 `WebModelGate` 분리**
   - `RoutedAi::resolve_attached`가 `(self.resolve(spec).await, spec.kind())`를 기준으로 분기하도록 `RoutedAi::run`과 맞춘다.
   - `(AiProviderKind::Antigravity, RunKind::Analysis)`는 `WebModelGate`를 기다리지 않고 즉시 `Ok(AiProviderKind::Antigravity)`를 반환한다.
   - `(AiProviderKind::Antigravity, RunKind::Collection)`일 때만 `self.gate.checked(...)`를 수행한다.
2. **브리핑 JSON 응답 추출 보강 (`JsonBriefingReplyReader`)**
   - `parse_dto`는 다음 순서로 `ReplyDto` 역직렬화를 시도한다: (a) 원문 전체(`trim`), (b) ` ```json ` / ` ```JSON ` / ` ``` ` 마크다운 코드 펜스 블록 내부, (c) 바깥 `{ ... }` 구간, (d) 문자열 리터럴·이스케이프를 존중한 최상위 균형 `{ ... }` 객체 순회.
   - 중첩 객체 내부를 억지로 뽑지 않고 최상위 객체 단위로만 검증하며, `#[serde(deny_unknown_fields)]` 및 도메인 검증(`Symbol`, `EvidenceNumber`, `UntrustedText`)은 기존대로 엄격하게 유지한다.
3. **브리핑 실패 시 화면 갱신 경로 (`JobActivityChanged` → `queryKeys.briefings`)**
   - `DomainEvent::BriefingFinished`는 성공 완료 시에만 발행하는 기존 도메인 계약과 OS 알림("아침 브리핑 준비 완료") 동작을 그대로 유지한다.
   - 대신 브리핑 작업 성공·실패 모두에서 발행되는 `JobActivityChanged`(`category: "jobs"`)의 프런트 무효화 계획(`useCoreEvent.ts`)에 `queryKeys.briefings`를 포함해, 실패 직후에도 최신 실패 시각과 사유를 즉시 다시 읽는다.
   - `store-sqlite`의 동일 날짜 실패 덮어쓰기 동작은 단위 테스트로 고정한다.
4. **작업 활동 일시 IPC 오류 복구 폴링 유지**
   - `activityRefreshMs(reply)`는 `reply === undefined`이거나 정상 응답에서 `queued`·`running`이 없을 때만 `0`을 반환하고, `reply.kind === "err"`일 때는 `busyRefreshMs`(`3000ms`)를 유지해 백엔드가 `idle`로 돌아온 상태를 스스로 복구 조회한다.

## 버린 대안

| 대안                                                                   | 버린 이유                                                                                                                                  |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `RunStructuredBriefing::fail`에서 `DomainEvent::BriefingFinished` 발행 | `NotificationEventSubscriber`가 실패 시에도 "아침 브리핑 준비 완료" OS 알림을 발송하고, 기존 `testkit-ports` 도메인 계약 테스트와 충돌한다 |
| 모든 `{` 위치에서 `ReplyDto` 역직렬화 시도                             | `{"wrapper":{"instruments":[]}}`처럼 허용되지 않은 최상위 필드로 감싼 잘못된 응답의 내부 객체를 오인 통과시킬 수 있다                      |
| `activityRefreshMs`에서 `undefined`에도 3초 폴링 활성화                | 초기 마운트 전·비활성 쿼리 상태에서도 불필요한 폴링이 돌 수 있으므로 명시적 `err` 응답에만 복구 폴링을 유지한다                            |
