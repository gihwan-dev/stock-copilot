# 리뷰 기록 SC-1a 수집 도구 뼈대와 비밀값 경계

## 브리프

GUI 앱 운영을 멈추고 데이터 수집만 명령줄 도구 `stock-collect`로 떼어 노션에 쌓는 결정(ADR 0272)의 1단계 첫 조각이다. 이번 조각에는 네트워크 호출이 없다. 리뷰 등급: 3(비밀값).

완료 기준:

1. 인자 없음 또는 `--help`면 한국어 사용법을 출력하고 0으로 끝난다. 환경변수와 네트워크에 닿지 않는다.
2. `check-env`는 `STOCK_COLLECT_TOSS_CLIENT_ID`·`_TOSS_CLIENT_SECRET`(필수), `_DART_API_KEY`·`_FRED_API_KEY`(선택), `_NOTION_TOKEN`(2단계부터 필수)이 있는지 없는지만 출력한다. 값·길이·앞뒤 글자·해시는 출력하지 않는다. 필수 항목이 없으면 전용 종료 코드로 끝난다. 비어 있거나 공백뿐인 값은 "없음"이다.
3. 비밀값을 받는 옵션, 알 수 없는 하위 명령·옵션을 거부한다.
4. `EnvSecretStore`는 `application::SecretStore`를 구현하고 `TossAccountRead`에 끼울 수 있다. 토스 client_id와 client_secret만 시작할 때 찍어 둔 값에서 준다. store와 remove는 메모리에만 쓴다. 모르는 키는 None이다. Debug 출력은 값을 가린다.
5. 의존 폐포에 `broker-toss-trade`, `order-execution`, `approval-command`, `secrets-keychain`, `ai-claude-code`, `ai-codex`가 없고, CI가 이를 강제한다.
6. 기존 하네스가 `toss-smoke`·`broker-toss-trade`의 에이전트 실행을 막는 정책에 `stock-collect`도 같은 방식으로 넣는다. 기존 테스트는 바꾸지 않는다.

손댈 범위: `crates/stock-collect/**`, `Cargo.toml` members, `Cargo.lock`, 새 크레이트 등록에 필요한 하네스 허용 목록·사례·arch-check 규칙, 훅 정책과 그 시험, 생성물.

## 커밋

| 회차 | 기준 SHA | 대상 SHA |
|---|---|---|
| 1 | 9645264c | aec1a192 |
| 2 | 9645264c | a1c5beab |
| 3 | 9645264c | e11c0d4d |
| 최종 수정(3회차 사소 반영, 추가 리뷰 없음) | 9645264c | 3186045b |

| SHA | 작성 | 내용 |
|---|---|---|
| f68319ed | 구현 워커 | 환경변수 확인 CLI와 `EnvSecretStore` 크레이트 추가 |
| 1306c236 | 구현 워커 | Antigravity 훅이 `stock-collect` 실행을 `toss-smoke`처럼 막음 |
| aec1a192 | 코디네이터 | xtask 기존 시험 두 곳(`ARCHITECTURE_CRATES`, clock-environment 허용 목록)에 등록 줄 추가. 병합 때 test-diff 승인 묶음으로 받는다 |
| 8a2f9a49 | 구현 워커 | `secret run` 풀기, 경로 구성 요소 단위 비교 |
| a1c5beab | 구현 워커 | `broker-toss`·`domain`을 dev 의존으로 옮기고 `dev-edges` 등록 |
| e11c0d4d | 구현 워커 | secret-cli 옵션 해석, glob·판단 불가 `cargo run` 대상 거부 |
| 3186045b | 구현 워커 | 상대 manifest를 작업 폴더로 해석, 유니코드 별칭·`CARGO_ALIAS_*`·`이름.` 형태 차단 |

## 구현 기록

| 회차 | 하네스 상태 | `resolvedModel` | 막힘 여부와 이유 |
|---|---|---|---|
| 1 | passed(코디네이터 등록 줄 추가 뒤) | Claude Opus 5.5 (`--model opus --effort high`, 같은 세션 하위 에이전트) | 처음에는 막힘: xtask 기존 시험 두 곳 등록 필요. 보호 경로라 코디네이터가 aec1a192로 처리 |
| 2 | passed | 같음 | 없음. 1회차 지적 2(실행 파일 시험)는 arch-check `process-spawn` 규칙 때문에 보류 |
| 3 | passed | 같음 | 없음 |
| 최종 | passed | 같음 | 없음 |

- 로컬 검사(최종): `cargo nextest run --locked -p stock-collect` 21/21, `node --test harness/antigravity-hooks/tests/*.test.mjs` 58/58, xtask `arch_check_cases`·`real_workspace_passes_arch_check` 6/6, xtask `workspace_members_match_architecture_layout`·`allowlists_hold_only_the_documented_paths` 통과, `sync-protected --check` 0건, Git 커밋 훅 적용.
- 세션 훅: 이 세션은 Claude Code다. Antigravity 훅은 적용되지 않았다. 코디네이터가 회차마다 대상 작업 사본의 HEAD·`git status`·인덱스 해시를 리뷰 전후로 비교했고, 모두 같았다.
- 환경 문제: 이 맥에서 rustup 1.99.1 `cargo`가 실행 직후 SIGKILL(137)로 죽는다. 로컬 검사와 커밋 훅은 cargo 1.95 실행 파일에 1.99.1 rustc를 지정해 돌렸다. CI 결과로 다시 확인해야 한다.

## 검사 끄기 목록

| 회차 | 파일과 줄 | 규칙 | 이유 | 리뷰어 판정 (다른 방법이 없었는가) |
|---|---|---|---|---|
| 1~3 | 없음 | | | `allow`·`expect`·건너뛰기 추가 0건. 허용 목록 등록 두 곳(`raw-types` `[[outside]] stock-collect`는 toss-smoke와 같은 분류, `source-checks`는 `main.rs`의 `args_os`와 환경변수 5개만 개별 허용)은 리뷰어가 매 회차 범위를 확인했다 |

## 리뷰

독립 리뷰어는 매 회차 새 detached 작업 사본에서 일한 Claude Opus 5.5(`--model opus --effort high`)다. 구현자 보고서는 주지 않았다.

### 회차 1 (aec1a192)

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| 1 | 중요 | `harness/antigravity-hooks/policy.mjs:81-92`, `adapter.mjs:1375` | `secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID -- stock-collect check-env` → allow (`nice`·`timeout`·`env -i` 형태는 deny) | 기준 6 취지. 도구가 안내하는 정식 실행 경로 | 샌드박스 안에서 `secret`이 키체인을 읽는지는 추정 |
| 2 | 사소 | `crates/stock-collect/src/main.rs:13-19` | 환경변수 이름 연결을 서로 바꿔도 21개 시험 통과, 실행 파일은 잘못 "있음" 출력 | RV-13 | 아님 |
| 3 | 사소 | `crates/stock-collect/Cargo.toml:9-10` | `src`에서 `broker-toss`·`domain` 사용 0건 | `dev-edges` 규칙을 일반 의존으로 비켜 감 | 아님 |

### 회차 2 (a1c5beab)

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| 1 | 중요 | `adapter.mjs:451` | `secret --no-mask run a=B -- stock-collect check-env` 등 하위 명령 앞에 옵션이 오는 형태가 allow | secret-cli `parseArgs`는 `--` 앞 어느 자리의 옵션이든 받음 | 아님 |
| 2 | 중요 | `adapter.mjs:1100-1104` | `cargo run --manifest-path crates/toss-smoke*/Cargo.toml` 등 7개: 기준 deny → 대상 allow | 요구 (b) 회귀 | 아님 |
| 3 | 사소 | `adapter.test.mjs:1893` | 시험 이름은 "builds stay allowed"인데 실제로는 `[watched-argument]` deny | RV-13 | 아님 |

### 회차 3 (e11c0d4d)

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| 1 | 사소 | `adapter.mjs:1194-1198` | `cargo run --manifest-path crates/toss-smoke.` 등 5개: 기준 deny → 대상 allow. cargo는 이 입력을 오류로 거부함 | 요구 (b) 글자 그대로 | 아님 |
| 2 | 사소 | `adapter.mjs:1555-1578` | `cd crates/stock-collect && cargo run --manifest-path Cargo.toml` allow | 이어받은 빈틈이지만 새로 막는 도구가 실행됨 | 아님 |

## 비판

비판자는 매 회차 새 detached 작업 사본에서 일한 Claude Opus 5.5(`--model opus --effort high`)다.

### 회차 1

| 번호 | 판정 | 증거 | 고친 등급과 이유 |
|---|---|---|---|
| 1 | 확정 | 임시 시험으로 allow 재현. `toss-smoke`·`src-tauri`도 같음 | 이번 작업 기준 사소(기존 정책과 "같은 방식"은 지킴). `secret` 실행기 빈틈 자체는 중요 별도 과제 |
| 2 | 확정 | `tests/*.rs`에 실행 파일 실행 없음 | 사소 유지 |
| 3 | 부분 확정 | dev 의존 규칙을 비켜 간 것은 확정. 실행 파일 링크 주장은 기각(`nm` 결과 기호 0개) | 사소 유지 |

추가 지적:

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| A | 사소 | `adapter.mjs:1420-1432` | `…/stock-collect-1a` 폴더에서 `cargo run --bin xtask -- arch-check` deny | 문자열 포함 비교의 오탐 | 아님 |
| B | 사소(문서) | `docs/harness.md:768` | 차단 표에 `stock-collect` 없음 | 문서 갱신 | 아님 |

### 회차 2

| 번호 | 판정 | 증거 | 고친 등급과 이유 |
|---|---|---|---|
| 1 | 확정 | 리뷰어 형태 전부 재현. `run` 뒤 옵션은 deny | 중요 유지 |
| 2 | 확정 | 기준과 대상을 나란히 판정. glob을 동적으로 다루는 시안은 기존 시험을 깨지 않음 | 중요 유지 |
| 3 | 확정 | `cargo test/build`는 기준과 대상 모두 `[watched-argument]` deny | 사소 유지 |

추가 지적:

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| A | 기존 빈틈 | `.claude/hooks/lib/bash-guard.mjs:2788` | `secret run a=B -- rm docs/harness.md` allow, `secret run a=B -- python3 -c …` allow (기준 커밋도 같음) | 공용 가드가 `secret`을 풀지 않음 | 아님 |

### 회차 3

| 번호 | 판정 | 증거 | 고친 등급과 이유 |
|---|---|---|---|
| 1 | 확정 | `-p` 표기 37가지를 `cargo pkgid`로 확인. 구성 요소에 이름 없이 풀리는 철자 없음 | 사소 유지 |
| 2 | 확정 | `cargo pkgid`로 `crates/stock-collect`에 해석됨을 확인. `cargo -C`는 stable에서 불안정 플래그라 실행 불가 | 사소 유지 |

추가 지적:

| 번호 | 등급 | 파일과 줄 | 재현 명령과 실제 출력 | 근거 | 추정 여부 |
|---|---|---|---|---|---|
| A | 사소 | `adapter.mjs:1194-1198` | APFS에서 `crates/ſtock-collect`(U+017F)가 실제 폴더로 풀리고 훅은 allow. `secret run … -- ./target/debug/ſtock-collect`도 allow | 이어받은 빈틈 | 아님 |
| B | 사소 | 환경 변수 대입 검사 | `CARGO_ALIAS_GO="run -p stock-collect" cargo go` allow, cargo는 별칭을 따름 | 이어받은 빈틈 | 아님 |

## 평가

| 번호 | 결정 | 이유 | 비판자의 기각을 뒤집었으면 그 이유 |
|---|---|---|---|
| R1-1 | 수정 | 리뷰어(중요)와 비판자(사소)의 등급이 갈려 높은 쪽 기준으로 처리 | - |
| R1-2 | 보류 → SC-H2 | arch-check `process-spawn` 규칙이 시험의 실행 파일 실행을 막음. 규칙을 넓히지 않음. 환경변수 이름 자체는 source-checks 허용 목록이 정확히 고정 | - |
| R1-3 | 수정 | 비용이 작음 | - |
| C1-A | 수정 | 연속 작업 사본마다 오탐 발생 | - |
| C1-B | 수정(코디네이터) | 이 기록과 같은 커밋에서 `docs/harness.md` 갱신 | - |
| C1 `secret` 실행기 빈틈 | 보류 → SC-H1 | 기존 하네스 전체 문제. 이번 범위 밖 | - |
| R2-1, R2-2 | 수정 | 확정된 중요 | - |
| R2-3 | 수정 | 비용이 작음 | - |
| C2-A | 보류 → SC-H1 | 기준 커밋에도 있던 공용 가드 빈틈 | - |
| R3-1, R3-2, C3-A, C3-B | 수정(마지막 회차, 추가 독립 리뷰 없음) | 모두 같은 훅 파일의 작은 수정 | - |

마지막 회차 수정(3186045b)의 회귀 증거:

- 기준 커밋 9645264c의 adapter와 최종 adapter를 같은 fixture로 나란히 판정했다. `adapter.test.mjs`의 `call` 입력 500건을 비교했다.
- 결과: deny→deny 285, allow→allow 81, allow→deny 130, deny→allow 4.
- deny→allow 4건은 1회차에 의도적으로 연 접두사 폴더 형태다(`docs/toss-smoke-notes`, `docs/broker-toss-trade-old`, `toss-smoke-notes.git`). 코디네이터가 비교표를 직접 확인했다.
- 기존 시험 입력에서는 deny→allow가 0건이다.

완료 기준 충족 여부(지적과 별개):

| 기준 | 판정 | 근거 |
|---|---|---|
| 1 | 충족 | 사용법 시험(환경 읽기 0회), 실행 파일 직접 확인 |
| 2 | 충족 | 출력이 존재 여부에만 의존한다는 바이트 비교 시험, 표식 문자열·앞뒤 4글자·길이 비노출 시험, 종료 코드 3 |
| 3 | 충족 | 16가지 형태 거부, 되비침 없음 |
| 4 | 충족 | 8개 시험, `TossAccountRead<EnvSecretStore, …>` 조립 확인 |
| 5 | 충족 | arch-check 위반 0건, 사례 `stock-collect-boundaries`가 dev 경로까지 금지 6종을 잡음 |
| 6 | 충족 | `secret run` 경유 포함, 훅 시험 58/58 |

## 측정

| 항목 | 값 |
|---|---|
| 리뷰 등급 | 3 |
| 리뷰 회차 | 3 (+ 마지막 회차 수정 1회) |
| 지적 수 | 리뷰 8건(중요 3, 사소 5), 비판 추가 6건 |
| 비판자의 기각률 | 0/8. 부분 기각 1건(R1-3의 실행 파일 링크 주장) |
| 등급 조정 | R1-1 중요→사소(비판자). 평가에서는 높은 쪽(중요)으로 처리 |
