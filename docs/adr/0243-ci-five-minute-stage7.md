# ADR 0243: CI 5분 단축 7차 — `merge-gate` macOS 2작업 병렬 분리 및 느린 검사 모듈 트리거 정밀화

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(7차 범위: `merge-gate.yml` macOS 단일 작업 병목 분리 및 `slow-tests.json` 모듈 트리거 정밀화)
- 관련 작업: `gihwan-dev/ci-5m-stage7`, ADR 0208(필수 검사 이름), ADR 0209(느린 테스트 예약 실행), ADR 0214(빌드 캐시와 나눈 작업), ADR 0232(1차 단축), ADR 0233(2차 단축), ADR 0236(3~5차 단축), ADR 0241(6차 단축)
- 대체하는 서술: ADR 0233의 `merge-gate` macOS 단일 작업(`merge-gate-macos`) 서술, ADR 0236의 `store-sqlite` 크레이트 단위 트리거(`crates/domain/`, `crates/application/`, `crates/adapters/store-sqlite/`) 서술
- 반영한 문서: `justfile`, `harness/check-list/justfile.json`, `.github/workflows/merge-gate.yml`, `harness/ci/split-jobs.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/slow-tests.json`, `harness/ci/workflow-policy/policy.json`, `harness/ci/tests/fast-gate-split.test.mjs`·`ruleset-merge-gate.test.mjs`·`slow-tests.test.mjs`·`clean-workflows.test.mjs`·`workflow-policy.test.mjs`·`h52-ci-contract.test.mjs`·`pr-node-checks.test.mjs`·`h59-capacity.test.mjs`, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

6차 단축(ADR 0241, PR #70 `TRAIN-16`) 병합 이후 `ci.yml (pull_request)` 벽시계는 `296s <= 300s`에 도달했고, `merge-gate.yml`의 Ubuntu 본 작업 8개도 전원 `47s ~ 282s <= 300s` 안에 들어왔다. 그러나 단일 `merge-gate-macos` 작업 하나가 macOS Rust 테스트와 정적·바인딩·`test-diff-macos`·Node 앱/훅 검사 9개 단계를 모두 직렬 실행해 300초를 넘겼다.

- **`TRAIN-16` (`run 47967178345`, 총 벽시계 `421s`)**: `merge-gate-scope` `20s` + `merge-gate-macos` `379s`(`cache 67s + fetch 28s + clippy 9.4s + sqlcipher 7.3s + generated-files 2.3s + nextest 117.3s + test-diff-macos 32.9s + tsc-violations 3.7s + macos-rust-app 27.0s + macos-only 32.3s + macos-hooks 11.9s`) + `merge-gate` 집계 `15s`.
- **`TRAIN-15` (`run 47955633689`, 대규모 풀스택 PR)**: `merge-gate-macos` `470s`(`clippy/sqlcipher/generated-files 85s` + `nextest 193s`[컴파일 `83s` + 실행 `110s`] + `test-diff-macos 32s` + macOS Node 검사 `61s`).
- **macOS 용량 예산**: 좀비 야간 변이 실행 정리 및 `ci.yml#macos`·`diff-mutants-macos` 단일 슬롯(`macos-mutants-slot-0`) 직렬화 이후 공개 저장소 macOS 동시 5슬롯 중 주간 상시 점유는 최대 1슬롯이다. 따라서 `merge-gate`에서 `macos-15` 2슬롯을 병렬 실행해도 동시 점유는 `1 + 2 = 3 <= 5`로 용량 예산 안에 안전하게 들어온다.
- **불필요한 느린 검사 기상**: `apps/desktop/tests/screen-number-width.test.mjs`(`~32s`)와 `harness/claude-hooks/tests/agent-stop.test.mjs`(`~11.9s`)의 무거운 통합·샌드박스 테스트가 `slow-tests.json` 밖에 있어 순수 백엔드/CI 변경에서도 매번 실행됐고, `store-sqlite` 느린 테스트 11건(`proposal_boundary_tests` `34.0s`, `signal_store_boundary_tests` `34.2s`, `instrument_mapping_*` 9건)은 `crates/domain/`·`crates/application/`·`crates/adapters/store-sqlite/` 전체를 트리거로 잡아 무관한 형제 모듈(`weekly_review.rs` 등) 변경에서도 모두 깨어났다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `justfile`의 `gate-macos`를 `slow-tests.mjs {{quote(base)}} nextest --macos-only` 단일 단계(`STOCK_COPILOT_PROPTEST_CASES=4096`)로 분리하고, 나머지 8개 단계(`clippy-packages`, `sqlcipher`, `generated-files`, `test-diff-macos`, `tsc-violations`, `--macos-rust-app`, `--macos-only`, `--macos-hooks`)를 `gate-macos-check`(`check-gate macos-check`)로 분리해 `.github/workflows/merge-gate.yml`에 `merge-gate-macos`와 `merge-gate-macos-check` 2작업을 `macos-15` 병렬로 둔다 | 두 작업의 합집합이 기존 9개 단계와 100% 일치(누락·중복 0건)하고 동일한 `macos` 통합 캐시(`macosUnifiedPackages` 피처 그래프 불변)를 복원한다. `TRAIN-16` 기준으로 `merge-gate-macos`가 ~215s, `merge-gate-macos-check`가 ~220s(비-UI·비-훅 변경에서는 ~175s)로 병렬 실행돼 `merge-gate-scope`(`20s`) + max(`215~220s`) + 집계(`15s`) <= `300s`에 진입하며, 주간 macOS 슬롯 점유도 `1 + 2 = 3 <= 5`를 유지한다 | 단일 `merge-gate-macos` 유지(벽시계 379~470s로 5분 초과 지속), `merge-gate` macOS 3슬롯 이상 분리(`1 + 3 = 4`로 야간·재시도 여유 축소 및 캐시 복원 중복 증가), `macos-rust-app`·`test-diff-macos`·`clippy` 축소(검증 약화) |
| `merge-gate-macos-check`에도 `needs: ["merge-gate-scope"]`·`if: "needs.merge-gate-scope.outputs.heavy != 'no'"`를 동일 적용하고, `GATE_APPROVAL_SKIPPED_JOBS`에 `merge-gate-macos`와 `merge-gate-macos-check` 두 작업을 모두 등록한다 | 승인 전용 커밋(`merge/approve-*`, `heavy == 'no'`)에서는 두 macOS 작업 모두 러너 할당 없이 `skipped`되고, `merge-gate-verdict.mjs`가 `merge-gate-scope` 성공+`heavy=no`+빈 출력인 경우에만 스킵을 허용하는 닫힌 실패 규칙을 두 작업에 동일하게 강제한다 | `merge-gate-macos-check`를 `heavy == 'no'`에서도 항상 실행(승인 전용 커밋에 불필요한 macOS 러너 1슬롯 점유), `merge-gate` 조건을 열어 스킵을 넓게 허용(fail-open 위험) |
| `harness/ci/slow-tests.json`에 `apps/desktop/tests/screen-number-width.test.mjs`의 빌드+Chromium+WKWebView 테스트 1건과 `harness/claude-hooks/tests/agent-stop.test.mjs`의 Git 픽스처·`sandbox-exec`·진입 스크립트 통합 테스트 10건을 등록하고, `harness/ci/slow-tests.mjs` `nodeTestExists`가 `sandboxTest(` 래퍼 호출을 인식하도록 확장한다 | 각 테스트의 실제 import 클로저(`entryImports`)와 비-JS 자산(`design/fonts/`, `apps/desktop/design-tokens/`, `apps/desktop/src/`, `harness/screen-audit/`, `.claude/`, `harness/claude-hooks/`, `harness/sandbox/`, `harness/agent-writable.txt`, `justfile`, 패키지 잠금)을 빠짐없이 트리거에 고정해 관련 변경 시 즉시 실행하고, 무관한 변경에서는 ~43s를 절감하며 야간 `just slow-tests`가 전수 실행한다 | `agent-stop.test.mjs` 파일 자체 수정(`apps/**` 또는 훅 테스트 파일 불필요 변경), 테스트 삭제·축소(검증 약화) |
| `store-sqlite` 느린 테스트 11건(`proposal_boundary_tests`, `signal_store_boundary_tests`, `instrument_mapping_*` 9건)의 `triggers`를 실제 Rust `use`/모듈 의존성을 전수 확인한 닫힌 집합(`@cargo`, `@store-sqlite-core`, `@proposal-boundary`, `@instrument-mapping-core` 및 테스트별 `testkit-ports`/`signals`/`proposal` 파일)으로 정밀화한다 | 크레이트 공통 기반(`Cargo.toml`, `src/lib.rs`, `store-sqlite`의 `src/shared.rs`·`src/worker.rs`·`src/connection.rs`·`src/failure.rs`·`src/migration.rs`·`src/schema.rs`·`migrations/`·`migrations.lock`·`schema.snapshot.sql`·`src/sql.rs`·`src/tests.rs`·`src/tests/`)과 실제 관련 모듈·테스트 경로가 바뀌면 즉시 실행되면서, 무관한 형제 모듈(`weekly_review.rs`, `briefing.rs`, `chat.rs` 등) 변경에서는 불필요하게 깨어나지 않는다. 야간 `just slow-tests`와 `master` 푸시 검사가 전수 회귀를 보완한다 | 크레이트 전체 디렉터리 트리거 유지(무관한 `domain`/`application`/`store-sqlite` 모듈 변경마다 ~100s 이상 불필요 실행), `store-sqlite` 공통 기반(`shared.rs`·`worker.rs`·`migrations/`) 누락(누락 위험) |

## 결과

- `merge-gate.yml`의 macOS 검사가 `merge-gate-macos`(Rust `nextest --macos-only`)와 `merge-gate-macos-check`(macOS 정적·바인딩·`test-diff-macos`·Node 앱/훅 검사 8단계) 2작업으로 병렬 분리되고, 두 작업의 합집합이 기존 9단계와 100% 일치한다.
- 승인 전용 커밋(`merge/approve-*`)에서는 두 macOS 작업 모두 러너 없이 건너뛰며 `merge-gate-verdict.mjs`가 닫힌 실패를 유지한다.
- `screen-number-width.test.mjs`·`agent-stop.test.mjs`의 무거운 브라우저·WKWebView·샌드박스·Git 통합 테스트와 `store-sqlite` 느린 테스트 11건이 실제 의존 경로 변경에서만 게이트에서 실행되고, 무관한 형제 모듈 변경에서는 야간 `just slow-tests`로 이관된다.
- 계약 테스트(`fast-gate-split.test.mjs`, `ruleset-merge-gate.test.mjs`, `slow-tests.test.mjs`, `clean-workflows.test.mjs`, `workflow-policy.test.mjs`, `h52-ci-contract.test.mjs`, `pr-node-checks.test.mjs`, `h59-capacity.test.mjs`)와 보호 생성물(`justfile.json`, `policy.json`, `hashes.json`, known-gaps)을 정합되게 갱신했다.

## 알려진 빈틈

- `apps/desktop/tests/screen-number-width.test.mjs`의 WKWebView/Chromium 숫자 폭 테스트 1건과 `harness/claude-hooks/tests/agent-stop.test.mjs`의 Git 픽스처·`sandbox-exec`·진입 스크립트 통합 테스트 10건은 관련 경로·import 클로저가 바뀐 PR·병합에서만 게이트에서 즉시 돌고, 무관한 변경에서는 야간 `nightly.yml`의 `just slow-tests`와 `master` 푸시 검사에서 돈다.
- `store-sqlite` 느린 테스트 11건(`proposal_boundary_tests`, `signal_store_boundary_tests`, `instrument_mapping_*` 9건)은 공통 기반 경로(`@cargo`, `@store-sqlite-core`)와 실제 `use`/모듈 의존 경로가 바뀐 PR·병합에서만 게이트에서 즉시 돌고, 무관한 형제 모듈 변경에서는 야간 `nightly.yml`의 `just slow-tests`에서 전수 실행된다. 향후 관련 모듈이 새 파일을 추가해 의존하면 `harness/ci/slow-tests.json` 트리거에도 함께 반영해야 한다.
- `harness/ci/slow-tests.mjs` 변경으로 `linux-test` 캐시 키(`hashFiles(..., 'harness/ci/slow-tests.mjs')`)가 1회 회전하며, `merge-gate-macos`·`merge-gate-macos-check` 2작업 병렬 분리 후 `merge-gate.yml` 실제 벽시계 `<= 300s` 달성 여부는 원격 `merge/**` 실측으로 최종 확인한다(비-Rust 슬롯 정책에 따라 로컬 `cargo` 빌드는 생략).
