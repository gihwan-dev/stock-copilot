# 리뷰 기록 item-247

## 브리프

개인 비서 인계(항목 247)로 `설정 > 고급 > 뉴스·데이터 > SEC 연락처`에서 SEC EDGAR 요청용 `User-Agent`(영문 이름 + 이메일, 또는 이메일 단독)를 저장하고 다시 읽을 수 있게 프런트엔드 검증과 화면 동기화·안내 문구를 백엔드 계약(`SecContactSetting::try_new`, `sec_contact_header`, `ContactUserAgent::try_new`)에 맞춘다. 신규 입력(`parseContact` → `ContactText`)은 `ContactUserAgent` 호환 부분집합을 강제하고, 저장된 설정 응답(`newsSettingsSchema.sec_contact`)은 기존 저장값을 모두 읽는 상위집합(`storedContactSchema` → `StoredContactText`)으로 받아 하위 호환을 보장하며, 실제 사용자 실명·이메일은 어디에도 하드코딩하지 않는다(ADR 0270). 리뷰 등급: 2.

## 커밋

| 회차 | 기준 SHA | 대상 SHA |
|---|---|---|
| 1 | 89dee2e7 | 2a7bde10 |
| 2 | 2a7bde10 | fde72ac5 |
| 3 (2차 중요·사소 수정) | fde72ac5 | c2487c58 |

## 구현 기록

| 회차 | 제공자·모델 | 검사 대상 HEAD | 검사 결과 | 막힘 |
|---|---|---|---|---|
| 1 | Claude Opus 5.5 (`--model opus --effort high`, Orca 구현 워커) + 코디네이터 보호 동기화 | 2a7bde10 | vitest `news-call-schema` 32/32, `front2-settings-news`·`u25-ux6-terms`·`u23-settings` 13/13, `tsc`·`eslint`·`knip.test`·`prettier`·`sync-protected --check` 0 실패, Git 커밋 훅 적용 | 없음 |
| 2 | Claude Opus 5.5 (`--model opus --effort high`, Orca 구현 워커) | fde72ac5 | vitest `news-call-schema` 39/39, `front2-settings-news`·`u25-ux6-terms`·`u23-settings` 17/17, `tsc`·`eslint`·`knip.test`·`prettier`·`sync-protected --check` 0 실패 (원격 `pr-static`에서 `contactSchema` 미사용 export 1건 검출), Git 커밋 훅 적용 | 없음 |
| 3 | Claude Opus 5.5 (`--model opus --effort high`, Orca 구현 워커) | c2487c58 | `harness/knip-check/check.mjs` 0 실패, vitest `news-call-schema` 39/39, `front2-settings-news`·`u25-ux6-terms`·`u23-settings` 20/20, `tsc`·`eslint`·`prettier`·`sync-protected --check` 0 실패, Git 커밋 훅 적용 | 없음 |

## 리뷰 (회차 1)

독립 리뷰어: Codex (`--model gpt-6.2-astra --effort high`, 읽기 전용 격리 사본, `impeccable` `critique`·`audit` 포함). 신규 검사 끄기 0건.

| 번호 | 등급 | 지적 | 비판·평가 |
|---|---|---|---|
| R1-1 | 차단 (RV-19 P0) | `news-schema.ts:111`이 신규 입력용 `contactSchema`를 그대로 써서 과거 UI나 백엔드가 허용해 저장된 `"a'b@example.com"`·244바이트 단독 이메일 등이 있으면 `get_news_settings` 응답 전체가 거부돼 설정 화면이 오류로 잠긴다 | 확정 → 수정. 응답용 `storedContactSchema`(`StoredContactText`, 1..=256바이트 인쇄 가능 ASCII)를 분리해 기존 저장값을 모두 읽고 화면에서 고치거나 비울 수 있게 했다 |
| R1-2 | 중요 (RV-19 P1) | `ContactWakeCards.tsx:69`가 `key={props.contact ?? ""}`로 서브트리를 리마운트해, 저장 대기 중 입력한 다음 초안이 앞선 응답 도착 시 지워지고 키보드 포커스가 `BODY`로 빠진다 | 확정 → 수정. `key` 리마운트를 제거하고 `{ seen, draft }` 비파괴 상태 전이로 편집 중 초안과 DOM·포커스를 보존했다 |
| R1-3 | 중요 (RV-19 P2) | 기존 저장값과 정규화 결과가 같은 공백 포함 입력(`" other@example.com "`)을 저장하면 서버에는 정규화 값이 가지만 입력 칸에는 공백이 남는다 | 확정 → 수정. 제출 즉시 `submitted` 값에 정규화 결과를 반영하도록 고쳤다 |
| R1-4 | 사소 | ADR 0270이 `sec_contact_header`가 단일 토큰일 때만 접두 재시도한다고 적었으나 실제로는 첫 `ContactUserAgent::try_new` 실패(`Err`)마다 `StockCopilot ` 접두 재시도를 수행한다 | 확정 → 수정. ADR 0270 서술을 실제 코드 동작과 일치시켰다 |

## 리뷰 (회차 2)

독립 리뷰어: Codex (`--model gpt-6.2-astra --effort high`, 읽기 전용 격리 사본, `impeccable` `critique`·`audit` 포함). 1회차 차단·P0 해소 확인, 신규 검사 끄기 0건.

| 번호 | 등급 | 지적 | 비판·평가 |
|---|---|---|---|
| R2-1 | 중요 (RV-19 P1) | 연락처 B 저장 직후 C를 연속 저장해 응답이 C → B 역순으로 도착하면, `useNewsSaver`(`model/news.ts:71`)가 늦은 B 성공 응답으로 쿼리 캐시를 덮어써 C 성공 시 입력값이 B로 되돌아가고 C 실패 시 재시도할 C가 B로 바뀐다 | 확정 → 수정. 훅 인스턴스별 `mutationKey`에서 마지막에 시작된 요청과 일치하는 응답만 캐시를 갱신하도록 고쳤다 |
| R2-2 | 중요 (RV-19 P2) | 저장된 A를 수정해 `editing`이 된 뒤 다시 정확히 A로 되돌리고 포커스를 옮기면 `editing`이 풀리지 않아 이후 외부 갱신 D가 입력 칸에 반영되지 않는다 (`ContactWakeCards.tsx:86`) | 확정 → 수정. 편집 값이 `asInput(state.seen)`과 같아지면 `synced`로 복귀하도록 고쳤다 |
| R2-3 | 사소 | ADR 0270이 응답 스키마를 백엔드 저장 경계와 같다고 적었으나 이메일 유무를 보지 않으므로 백엔드 저장 경계의 상위집합(완화된 읽기 경계)이 정확한 표현이다 | 확정 → 수정. ADR 0270에 상위집합 설명과 연속 저장·원값 복원 규칙을 반영했다 |

### 코디네이터 최종 수정 평가 (fde72ac5 → c2487c58)

리뷰 등급 2 상한 규칙(`docs/workflow.md` 2.6)에 따라 2회차에서 실행으로 재현된 중요 2건·사소 1건 및 원격 `pr-static` `knip-check` 미사용 export(`contactSchema` 모듈 내부화)를 `c2487c58`에서 수정하고 코디네이터가 직접 diff와 회귀 결과를 평가했다.
- 수정 범위: `apps/desktop/src/shared/ipc/schema.ts`, `apps/desktop/src/features/settings-news/model/news.ts`, `apps/desktop/src/features/settings-news/ui/ContactWakeCards.tsx`, `apps/desktop/tests/front2-settings-news.test.mjs`, `docs/adr/0270-sec-contact-name-and-email-format.md`.
- 회귀 검증: `node harness/knip-check/check.mjs` 0 failure(s), Vitest `news-call-schema.test.ts` 39/39 통과, DOM·용어·설정 통합(`front2-settings-news`, `u25-ux6-terms`, `u23-settings`) 20/20 통과(역순 응답 C 성공/C 실패 + 늦은 B 성공 2건 및 원값 복원 후 외부 갱신 1건 포함), `tsc --noEmit`·`eslint`·`prettier --check`·`sync-protected --check` 모두 0 실패. 완료 기준 1~5 충족 확인.

## 측정

| 항목 | 값 |
|---|---|
| 리뷰 등급 | 2 |
| 리뷰 회차 | 2 |
| 지적 수 | 1회차 차단 1·중요 2·사소 1, 2회차 차단 0·중요 2·사소 1 (전량 확정·수정) |
| 비판자 기각률 | 0% (0/7) |
| 코디네이터 기각 번복률 | 0% (0/0) |
| 사후 버그 확인 기각 건수 | 0 |
| 구현 모델 | Claude Opus 5.5 (`--model opus --effort high`) |
| 리뷰 모델 | Codex (`--model gpt-6.2-astra --effort high`) |
