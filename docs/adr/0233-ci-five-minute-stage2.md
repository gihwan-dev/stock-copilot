# ADR 0233: CI 5분 단축 2차 — 커버리지 3조각·이중 빌드 제거·정적 AST 분리·macOS Rust 패키지 범위 축소·단일 슬롯 직렬화

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(2차 PR 범위: `linux-coverage`·`linux-static`·`merge-gate-macos-rust`·`merge-gate-macos-app`·macOS 슬롯 경합 해소)
- 관련 작업: `gihwan-dev/ci-5m-stage2`, ADR 0232(1차 단축), ADR 0214(빌드 캐시 보안), ADR 0208(필수 검사 이름), ADR 0164·0205(`test-diff` 승인 묶음)
- 대체하는 서술: ADR 0232의 단일 `linux-coverage`·단일 `linux-static`·`linux-test-1..5` 5조각, `gate-macos-rust`의 전체 워크스페이스 `clippy`·`nextest`·`test-diff`·중복 `arch-check`, `merge-gate-macos-app`의 `check-list.test.mjs`·`generated-files.test.mjs`·`fetch-cargo` 배치, `ci.yml` `diff-mutants-macos`의 2슬롯(`max-parallel: 2`) 서술
- 반영한 문서: `crates/xtask/src/coverage_check.rs`, `crates/xtask/src/coverage_check/shard.rs`, `crates/xtask/src/coverage_check/shard_tests.rs`, `crates/xtask/src/nextest_list.rs`, `crates/xtask/src/test_diff.rs`, `crates/xtask/src/test_diff/platform_split_tests.rs`, `crates/xtask/src/lint_file.rs`, `crates/xtask/src/disable_control.rs`, `crates/xtask/src/main.rs`, `harness/ci/coverage-shard.mjs`, `harness/ci/linux/exclusions.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/macos-app-tests.json`, `harness/ci/macos-rust-app-tests.json`, `harness/ci/split-jobs.mjs`, `harness/ci/build-cache.mjs`, `harness/tsc-violations/check.mjs`, `apps/desktop/tests/screen-number-width.test.mjs`, `justfile`, `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `harness/ci/workflow-policy/check.mjs`·`policy.json`, `harness/check-list/justfile.json`, `.codex/config.toml`, `harness/claude-hooks/hashes.json`, `harness/ci/tests/coverage-shard.test.mjs`·`fast-gate-split.test.mjs`·`pr-node-checks.test.mjs`·`clean-workflows.test.mjs`·`ci-plumbing.test.mjs`·`workflow-policy.test.mjs`·`ruleset-merge-gate.test.mjs`·`h59-capacity.test.mjs`·`h63-diff-mutants.test.mjs`, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

1차 PR(ADR 0232, PR #56)이 반영된 `merge/TRAIN-8` 실측(`merge-gate` Run 47802377547, PR CI Run 47794750670)에서 대부분의 작업이 5분 안으로 들어왔으나 네 병목이 300초를 넘겼다.

- **PR CI `linux-coverage` (6분 56초 = 416초)**: `crates/xtask/src/coverage_check.rs`가 계측 빌드 전에 비계측 `list_tests`로 4개 크레이트를 먼저 컴파일(~69초)하고, 단일 러너에서 2,754개 테스트(프로퍼티 테스트 28개 × 4,096회)를 모두 계측 실행(~218초+)했다.
- **PR CI `linux-static` (5분 13초 = 313초)**: `clippy` + `deny` + `xtask` AST 검사 7종(`arch-check`, `source-check`, `sql-check`, `migration-check`, `capability-check`, `raw-types`, `disable-check`)이 한 작업에서 직렬 실행되어 300초를 13초 넘겼다.
- **병합 검사 `merge-gate-macos-rust` (17분 12초 = 1,032초)**: `nextest --macos-only`가 `--workspace`로 플랫폼 중립 18개 크레이트 테스트 바이너리까지 재컴파일하고, `clippy`·`test-diff`·`arch-check`도 Linux에서 이미 검사하는 중립 크레이트를 전부 다시 빌드·검사했다.
- **병합 검사 `merge-gate-macos-app` (큐 대기 7분 41초 + 실행 5분 22초 = 322초)**: 직전 `master` 푸시의 `ci.yml` `macos` + `diff-mutants-macos`(`max-parallel: 2`)가 계정 macOS 3슬롯을 모두 점유해 큐 대기가 발생했고, `merge-gate-macos-app` 안의 `check-list.test.mjs`가 Rust 캐시 없이 `xtask`를 처음부터 컴파일(`cargo nextest list --package xtask`)하고 `fetch-cargo`로 툴체인을 내려받으며 ~200초를 썼다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `coverage_check.rs`에서 선행 비계측 `list_tests` 호출을 제거해 `cargo llvm-cov nextest --locked --no-report --no-tests=fail`을 바로 실행하고, 실패한 경우에만 `list_tests`로 테스트 0건(`UntestedFile`) 여부를 판별한다 | 정상 실행(테스트 존재)에서 비계측 중복 빌드(~69초)를 완전히 없애면서도 `UntestedFile`·컴파일 오류·테스트 실패 판정을 100% 동일하게 유지한다 | 선행 `list_tests` 유지, `UntestedFile` 검사 제거 |
| `coverage-check *args:`와 `coverage_check/shard.rs` + `harness/ci/coverage-shard.mjs`로 커버리지를 `linux-coverage-1..3` 3조각(`--partition hash:1/3..3/3`)으로 병렬 실행하고, 각 조각의 정책 해시·파일 구조 해시·RLE 비트열을 deflate+base64url로 출력해 `linux` 집계 작업에서 비트 OR 병합·검증한다 | 허용 액션 외 새 외부 액션(`upload-artifact` 등)이나 PR 캐시 저장 없이, 기존 5개 규칙(`BelowThreshold`, `UncoveredLine`, `UntestedFile`, `UncoveredRegion`, `UnmeasuredFile`)·100% 임계값·`PROPTEST_RNG_SEED=5`·4,096회 프로퍼티 테스트를 단 1비트도 완화하지 않고 클린 PR 벽시계를 4분 이내로 줄인다. 조각당 출력이 10KB 미만(상한 32KB)이라 `toJSON(needs)` 환경 변수 한도(128KB) 안에서 안전하다 | `actions/upload-artifact` 추가(허용 액션 확대), `opt-level=1` 적용(계측 왜곡 위험), 커버리지 임계값·프로퍼티 횟수 완화 |
| `linux-check`를 `linux-clippy-check`(`linux-static`)와 `linux-arch-check`(`linux-arch`, 독립 캐시 `linux-arch`)로 나누고 `linux-test`를 5조각에서 3조각(`linux-test-1..3`)으로 재조정한다. `just linux-check`는 두 레시피를 차례로 불러 `nightly.yml`과 로컬 계약을 그대로 유지한다 | `linux-static`을 313초에서 ~180초로 줄이면서 `LINUX_PARTS`(11) + `PR_PARTS`(7) = 18(`signatures` 포함 PR 19 <= 20, `merge/**` 20 <= 20)으로 Ubuntu 20슬롯 한도를 넘기지 않는다 | `linux-test` 5조각 유지(총 21~22개로 Ubuntu 큐 대기 발생) |
| `exclusions.mjs`에 `macos-clippy`·`macos-packages`를 추가해 `gate-macos-rust`의 `clippy-packages`는 Linux 제외 5개 크레이트만, `nextest --macos-only`는 Linux 제외 5개 크레이트 + `xtask`(2개 샌드박스 모듈)만 빌드·실행하고, 중복 `arch-check`는 `linux-arch`에만 둔다. `test-diff`는 `gate-test-diff-linux`(`merge-gate-static` 전용 단계, `linux-test` 캐시 복원, `ci.yml` PR 작업에서는 실행하지 않음)와 `test-diff-macos`(`gate-macos-rust`)로 나눠 합집합이 전체 워크스페이스 100%임을 계약 테스트로 고정한다 | macOS에서 중립 18개 크레이트의 재컴파일을 제거해 `merge-gate-macos-rust`를 17분 12초에서 3~4분 이내로 줄이고, PR CI(`pr-static`)가 캐시 없이 19개 크레이트 테스트 바이너리를 빌드하거나 병합 전 승인 묶음이 아직 없는 PR을 오탐으로 막는 문제를 차단하면서 병합 검사(`merge-gate`)의 Linux+macOS 합집합 100%를 유지한다 | macOS에서 전체 `--workspace` 유지, `test-diff`를 `gate-static`/`ci.yml` PR 작업에 넣어 승인 묶음 절차와 충돌·PR 시간 초과 유발 |
| `crates/xtask/src/lint_file.rs`의 `lint_text`·`prettier`·`eslint` 외부 도구 호출을 `std::thread::scope`로 병렬화하고, `crates/xtask/src/disable_control.rs`의 `new_rows_for`가 전체 저장소(`all_rows`) 대신 변경 파일 집합만 검사하도록 줄인다 | `linux-test-xtask-1`의 `examples_apply_and_fail_the_expected_checks`(105.9초)와 `gate-static`의 `disable-report-since` 중복 스캔(~21초)을 기존 테스트·판정 규칙 변경 없이 절반 이하로 줄여 PR CI 모든 작업을 5분 이내로 안착시킨다 | 기존 Rust 테스트 수정(`test-diff` 승인 묶음 필요), 외부 린터 검사 생략 |
| `apps/desktop/tests/check-list.test.mjs`와 `generated-files.test.mjs`를 `harness/ci/macos-rust-app-tests.json`(`--macos-rust-app`)으로 분리해 이미 `xtask`와 `src-tauri`가 빌드된 `merge-gate-macos-rust`에서 실행하고, `merge-gate-macos-app`에서 `fetch-cargo`를 제거하며 `tsc-violations/check.mjs`와 `screen-number-width.test.mjs` 내부를 병렬화한다 | 캐시 없는 `merge-gate-macos-app`의 `xtask` 풀 컴파일(~160초)과 툴체인 다운로드(~50초)를 제거해 실행 시간을 322초에서 ~80초로 줄인다 | `merge-gate-macos-app`에 2GB macOS 캐시 복원 추가 |
| `ci.yml`의 `macos`와 `diff-mutants-macos`가 같은 단일 슬롯 동시성 그룹(`group: "macos-mutants-slot-0"`, `queue: "max"`, `cancel-in-progress: false`)을 공유하고 `diff-mutants-macos`의 `max-parallel`을 1로 제한한다. `workflow-policy`가 이 단일 슬롯 공유와 `nightly.yml`의 `macos-mutants-slot-` 접두사 공유를 함께 강제한다 | 직전 `master` 푸시의 `ci.yml`이 macOS 슬롯을 최대 1개만 점유하므로 계정 3슬롯 한도에서 `merge-gate` 2작업(`macos-rust`, `macos-app`)용 2슬롯이 항상 비어 큐 대기가 0초가 된다. `nightly.yml`의 야간 2슬롯 변이 속도도 유지한다 | `diff-mutants-macos` `max-parallel: 2` 유지(macOS 3슬롯 고갈로 7분+ 대기), `cancel-in-progress: true`로 `master` 실행 취소 |

## 결과

- `linux-coverage`의 비계측 중복 빌드가 사라지고 3조각 병렬 실행 + `linux` 집계 병합으로 클린 PR에서도 벽시계 4분 이내로 단축된다.
- `linux-static`과 `linux-arch` 분리로 정적 검사가 300초 이내로 내려오며, `linux-test` 3조각 재조정으로 PR(19슬롯)·`merge/**`(20슬롯) 모두 Ubuntu 20슬롯 한도 안에서 큐 대기 없이 실행된다.
- `merge-gate-macos-rust`는 macOS 전용 5개 크레이트(+ `xtask` 2개 샌드박스 모듈)만 빌드·검사하고, `merge-gate-macos-app`은 순수 Node/Chromium/WKWebView/`sandbox-exec`만 실행해 두 macOS 병합 작업 모두 5분 이내로 단축된다.
- `ci.yml`의 `macos`와 `diff-mutants-macos`가 `macos-mutants-slot-0` 단일 슬롯을 공유해 `merge-gate`의 macOS 큐 대기가 사라진다.
- `master-protect` 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`)과 ADR 0214 캐시 보안 원칙, 기존 Rust 테스트는 변경하지 않았다.

## 알려진 빈틈

- 분할 커버리지 병합(`harness/ci/coverage-shard.mjs merge`)은 `toJSON(needs)` 환경 변수 크기를 작게 유지하기 위해 실패 시 파일별 미커버 줄 수·영역 수를 보고하고 정확한 줄 번호 목록은 로컬 `just coverage-check` 실행으로 확인한다. 통과·실패 판정과 5개 규칙·임계값·예외 적용은 단일 실행과 동일하다.
- `gate-macos-rust`의 `clippy-packages`와 `test-diff-macos`는 병합 전 macOS 전용 5개 크레이트만 검사하고 플랫폼 중립 19개 크레이트는 Linux(`linux-static`·`merge-gate-static`)에서 검사한다. 전체 워크스페이스 macOS `clippy`·`test-diff`는 병합 뒤 `master` 푸시의 `macos` 작업과 야간 검사에서 계속 돈다.
