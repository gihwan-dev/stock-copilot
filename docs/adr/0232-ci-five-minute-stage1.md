# ADR 0232: CI 5분 단축 1차 — macOS 슬롯 2개 축소·Ubuntu 이관·불필요 준비 제거·화면 감사·xtask 병렬화

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(1차 PR 범위: 워크플로·슬롯·Ubuntu 이관·Playwright 병렬화, PR #56 실측 반영)
- 관련 작업: `gihwan-dev/ci-5m-plan`, ADR 0208(필수 검사 이름), ADR 0209(느린 테스트 예약 실행), ADR 0214(빌드 캐시와 나눈 작업), ADR 0220(PR 전용 Ubuntu 작업)
- 대체하는 서술: ADR 0214의 `merge-gate` macOS 4작업(`merge-gate-app-1..2`·`merge-gate-hooks`) 배치와 `linux-test-part`의 `count:$1` 6조각 분할, ADR 0220의 `merge-gate-hooks`·화면 감사 PR 제외 및 `app-linux` 4조각 서술
- 반영한 문서: `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `justfile`, `harness/check-list/justfile.json`, `harness/ci/split-jobs.mjs`, `harness/ci/build-cache.mjs`, `harness/ci/tools.mjs`, `harness/ci/require-base.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/macos-app-tests.json`, `harness/ci/screen-audit-tests.json`, `harness/ci/macos-hook-tests.json`, `harness/ci/workflow-policy/check.mjs`·`policy.json`, `harness/screen-audit/run.mjs`, `.claude/hooks/lib/paths.mjs`, `harness/claude-hooks/tests/allowlist.test.mjs`, `apps/desktop/tests/chat-panel-overlap.test.mjs`, `harness/ci/tests/fast-gate-split.test.mjs`·`pr-node-checks.test.mjs`·`ruleset-merge-gate.test.mjs`·`clean-workflows.test.mjs`·`ci-plumbing.test.mjs`·`h52-ci-contract.test.mjs`·`workflow-policy.test.mjs`·`h59-capacity.test.mjs`, `Cargo.toml`, `crates/adapters/sources/Cargo.toml`, `Cargo.lock`, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

ADR 0214·0220 이후 실측에서 두 워크플로 모두 목표(300초)를 넘겼다.

- **PR CI (`run 47777568491`, 벽시계 502초 = 8분 22초)**: `linux-test-3` 480초(불필요한 `cargo-mutants` 소스 빌드 59초 + `xtask` 느린 테스트가 샤드 3에 집중되어 컴파일·실행 400초), `linux-coverage` 469초(불필요한 `cargo-mutants` 76초 + 계측 빌드·실행 368초), `linux-static` 348초(`cargo-mutants` 59초 + 정적 검사 270초).
- **병합 검사 (`merge-gate.yml`, `run 47765321383` 1037초 = 17분 17초 / `run 47760794584` 784초 = 13분 04초)**: 개인 계정의 macOS 동시 러너 한도가 5개가 아니라 **3개**였다. 직전 `master` 푸시의 `ci.yml` `macos` 작업이 1슬롯을 점유한 상태에서 `merge-gate`의 macOS 4작업(`macos-rust`, `app-1`, `app-2`, `hooks`)이 남은 2슬롯을 두고 경합해 `merge-gate-macos-rust`가 **큐 대기만 362초(6분)** 걸렸다. 또한 Node 전용 작업(`app-1`, `app-2`, `hooks`)이 `require-base`의 `xtask` 실행 때문에 Rust 빌드 캐시 복원·`cargo-mutants`·`fetch`에 75~115초를 썼고, `screen-window-fill`(208초)·`chat-panel-overlap`(181초)이 직렬 실행됐다.
- **PR #56 첫 CI 실측 (`run 47789437845`)**: `linux-coverage` 실행 시간은 289초로 이미 300초 이내로 줄었으나 PR Ubuntu 작업 19개 + `signatures` 1개가 계정 동시 20개 한도에 걸려 90초 대기했다. 또한 단일 `linux-test-xtask` 작업이 `[unoptimized]`(`opt-level=0`) 상태에서 507개 `xtask` 테스트를 모두 실행하며 661초(상위 3개 순수 Rust 규칙 자기 검사 합계 813초)가 걸렸고, Linux 대소문자 구분 파일시스템에서 `realTarget`이 `.GIT`/`JUSTFILE`을 풀지 못해 훅 테스트 2건이 달랐으며, `pr-hooks-linux-2`가 `fetch-cargo` 없이 병렬 `cargo`를 호출해 `rustup` 1.99.1 자동 설치가 충돌했다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 변이 검사를 실행하지 않는 작업(`linux-static`, `linux-test-1..5`, `linux-coverage`, `merge-gate-static`, `merge-gate-macos-rust`, Node 전용 `merge-gate` 작업)에서 `cargo-mutants` 설치를 빼고, Rust만 필요한 작업은 `tools.mjs fetch-cargo`를 쓰며, `just deny`를 돌리지 않는 작업에서 `advisory db`를 뺀다 | `ubuntu-24.04-arm`에서 매 실행 59~76초를 쓰던 `cargo-mutants` 소스 빌드를 제거한다. 검사 범위는 바뀌지 않는다 | 모든 작업에 `cargo-mutants` 유지 |
| 제품 크레이트 테스트는 `linux-test-1..5`(5조각, `--exclude xtask --partition "hash:$1"`)로 균등 분산하고, `xtask` 테스트는 `linux-test-xtask-1..2`(2조각, `ubuntu-24.04`, `taiki-e/install-action`으로 `cargo-mutants@27.1.0` 미리 빌드된 바이너리 2초 설치, `slow-tests.mjs --linux-xtask --partition=hash:k/2`, 독립 캐시 종류 `linux-test-xtask`, `mutants_check.rs`와 같은 `CARGO_PROFILE_DEV/TEST_OPT_LEVEL=1` + `DEBUG_ASSERTIONS=true` + `OVERFLOW_CHECKS=true`)로 분리해 `linux` 닫힌 집계에 포함한다 | `opt-level=1`로 순수 Rust AST/TOML 변이 자기 검사 상위 3건의 실행 시간을 813초에서 65초 수준으로 줄이고 2조각으로 나눠 하네스 변경 PR에서도 300초 이내로 끝낸다. 일반 PR에서는 `slow-tests.json` 정책에 따라 미변경 느린 테스트를 야간으로 미룬다 | `linux-test-xtask` 단일 작업·`opt-level=0` 유지(661초 회귀), `Cargo.toml`에 `[profile]` 추가(`source-check` 금지) |
| PR·병합 검사의 Ubuntu 동시 작업 수를 조정해(`linux-test` 5조각 + `linux-test-xtask` 2조각 + `app-linux` 2조각) PR CI 총 Ubuntu 작업을 18개(`ci.yml` 17 + `signatures` 1), `merge/**` 총 Ubuntu 작업을 19개로 계정 20개 한도 아래에 고정한다 | PR #56에서 20개 한도 경합으로 발생한 `linux-coverage` 90초 큐 대기를 없앤다. 계약 테스트가 `LINUX_PARTS.length + PR_PARTS <= 18`을 고정한다 | `app-linux` 4조각 + `linux-test` 6조각 유지(20~21개로 대기 발생) |
| Node 전용 `gate-*` 레시피(`gate-macos-app`, `gate-screen`, `gate-app-linux`, `gate-hooks-linux-1`, `gate-hooks-linux-2`)는 `require-base` 대신 `harness/ci/require-base.mjs`(`require-base-node`)로 기준 커밋을 검증하고 Rust 빌드 캐시 복원을 제거한다. `pr-hooks-linux-2`는 `merge-gate-hooks-linux-2`와 대칭으로 `fetch-cargo`를 선행 실행한다 | `xtask` 빌드 없는 작업당 75~115초 준비 시간을 없애고, `hooks-linux-2`의 병렬 `node --test` 전에 고정 `rust-toolchain.toml`(1.99.1) 설치와 크레이트 내려받기를 한 번 동기 실행해 `rustup` 경합을 차단한다 | Node 작업마다 1GB+ Rust 캐시 복원, `pr-hooks-linux-2`에서 `fetch-cargo` 생략 |
| `merge-gate`의 macOS 작업을 **4개 → 2개**(`merge-gate-macos-rust`, `merge-gate-macos-app`)로 줄이고, `ci.yml`의 `macos` 작업에 `concurrency: { group: "ci-master-macos", queue: "max", cancel-in-progress: false }`를 둔다 | 계정 3슬롯 한도에서 `master` `macos` 1슬롯과 `merge-gate` 2슬롯이 겹쳐도 `1 + 2 = 3`으로 큐 대기가 0초가 된다. `master` 실행은 취소·드롭 없이 직렬화된다 | macOS 4작업 유지(항상 대기 발생), `master` 실행 취소(`cancel-in-progress: true`) |
| 플랫폼 중립 훅·하네스 CI 테스트(`merge-gate-hooks-linux-1` `ubuntu-24.04-arm`, `merge-gate-hooks-linux-2` `ubuntu-24.04` x64 + prebuilt `cargo-mutants`)와 Chromium 전용 화면 감사 9개(`harness/ci/screen-audit-tests.json`, `merge-gate-screen-1..2` `ubuntu-24.04` 사전 설치 Chrome 사용)를 Ubuntu로 옮기고, 짝 PR 작업(`pr-screen-1..2`, `pr-hooks-linux-1..2`)을 `ci.yml`에 추가한다. `.claude/hooks/lib/paths.mjs`의 `realTarget`이 대소문자 구분 파일시스템에서도 존재하지 않는 대소문자 변형 조각(`.GIT`, `JUSTFILE` 등)을 대소문자 접기(`folded`)로 실존 항목까지 해석한다 | macOS 전용 의존(`sandbox-exec`의 `agent-stop.test.mjs`, WKWebView의 `screen-number-width.test.mjs`, 대소문자 구분 `tsc-violations`·`check-list.test.mjs`, `src-tauri` 생성 `generated-files.test.mjs`)만 `merge-gate-macos-app`에 남긴다. `realTarget` 보강으로 macOS·Linux 양쪽에서 동일한 보안 판정(`forbidden-path,unsafe-path`·`protected-path,unsafe-path`)을 보장한다 | 훅 테스트 기대값 완화, 훅·화면 감사를 macOS에 유지 |
| `harness/screen-audit/run.mjs`의 `auditWith`가 최대 4개 컨텍스트를 동시에 검사(`runPooled`, 실패 시 중단 플래그와 `Promise.allSettled`로 잔여 워커 정리 후 첫 예외 재전파)하고, `apps/desktop/tests/chat-panel-overlap.test.mjs`도 시나리오를 동시 실행한다 | 직렬 208초·181초 걸리던 화면 감사와 겹침 검사를 로컬 실측 40.6초·43.4초로 줄이면서 모든 시나리오·크기·테마 단언과 브라우저 종료 안전성을 유지한다 | 시나리오·크기·테마 축소 |
| ADR 0214의 캐시 보안 원칙(PR 캐시 복원 금지, `master` 푸시 전용 저장, SHA 바인딩 ref + `guard` + `restore` 출처 확인)과 `master-protect` 필수 체크 4개(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`)를 그대로 유지한다. 신규 RustSec 권고(`RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`) 대응으로 `serde_json`을 `1.0.154`에서 패치 버전 `1.0.157`로 올린다 | 보안 경계·ruleset·`deny.toml` 정책 약화 없이 1차 단축과 보안 권고 패치를 함께 적용한다 | PR 캐시 복원 허용, `deny.toml` 예외 추가 |

## 결과

- `merge-gate`의 macOS 동시 작업 수가 4개에서 2개로 줄고 `master` `macos`가 1슬롯으로 직렬화되어, 계정 3슬롯 한도 안에서 큐 대기(기존 362초)가 사라진다.
- PR CI·`merge/**`의 동시 Ubuntu 작업이 계정 20개 한도 아래(18개·19개)로 유지되어 `linux-coverage`(실측 289초)의 큐 대기(90초)가 사라진다.
- `linux-test-xtask-1..2`의 2조각 분할과 `opt-level=1`로 하네스 변경 PR에서도 `xtask` 벽시계가 661초에서 300초 이내로 줄어든다.
- `realTarget` 대소문자 접기 보강과 `pr-hooks-linux-2`의 `fetch-cargo` 선행으로 Linux 훅·CI 계약 테스트가 macOS와 동일하게 통과한다.
- 기존 테스트 갱신: `fast-gate-split`, `pr-node-checks`, `ruleset-merge-gate`, `clean-workflows`, `ci-plumbing`, `h52-ci-contract`, `workflow-policy`, `h59-capacity`, `allowlist`, `chat-panel-overlap`. 기존 Rust 테스트는 바꾸지 않았다.

## 알려진 빈틈

- 1차 PR은 워크플로·슬롯·Ubuntu 이관·Playwright 병렬화·`xtask` 최적화까지 다루며, `linux-coverage`의 이중 빌드 제거·분할과 `merge-gate-macos-rust`(플랫폼 중립 크레이트 테스트 바이너리 재컴파일·중복 `clippy`/`arch-check`)의 Rust/xtask 내부 단축은 2차 PR에서 이어서 줄인다.
- `merge-gate-screen-1..2`(Chromium 화면 감사)와 `merge-gate-hooks-linux-1..2`(플랫폼 중립 훅·하네스 CI 테스트)는 병합 전 Ubuntu에서 돌고 macOS에서는 병합 뒤 `master` 푸시의 `macos` 전체 `just check`와 야간 검사에서 돈다. macOS 전용 의존이 확인된 테스트(`agent-stop.test.mjs`, `screen-number-width.test.mjs`, `check-list.test.mjs`, `generated-files.test.mjs`, `tsc-violations`)는 `merge-gate-macos-app`에서 병합 전에도 돈다.
