# ADR 0263: CI 5분 단축 10차 — `merge-gate-macos` `test-diff` 병렬·재사용·`gen-bindings` 단독 링크·`src-tauri` 증분 유지·느린 테스트 15건 정밀 분리·후행 3레인 병렬화 및 `fetch-macos` 병렬화

- 상태: 제안
- 날짜: 2026-12-10
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(10차 범위: `merge-gate-macos` `src-tauri` 변경 포함 웜 캐시 `exec`를 `406s → <= 210~235s`로 `170s+` 단축해 정상 큐 기준 `merge-gate.yml` 전체 벽시계 `<= 270~290s` 달성, `just check` 49개 검사 합집합·필수 체크 4종·ADR 0214 캐시 보안·기존 Rust `#[test]` 불변 100% 보존)
- 관련 작업: `gihwan-dev/ci-5m-stage10`, ADR 0208(필수 검사 이름), ADR 0214(빌드 캐시와 나눈 작업), ADR 0232(1차), ADR 0233(2차), ADR 0236(3~5차), ADR 0241(6차), ADR 0243(7차), ADR 0254(8차), ADR 0262(9차)
- 대체하는 서술: ADR 0262의 `gate-macos` 직렬 후행 실행·`genBindingsBuildArgs` `--bins --tests` 전체 바이너리 링크·macOS `build-cache.mjs` `incremental` 전량 삭제 및 `ci.yml#macos`·`merge-gate.yml#merge-gate-macos`의 `tools.mjs fetch-cargo` 단독 실행 서술
- 반영한 문서: `crates/xtask/src/test_diff.rs`, `crates/xtask/src/test_diff/perf_equivalence_tests.rs`, `harness/generated-files/generated.mjs`, `harness/ci/tools.mjs`, `harness/ci/build-cache.mjs`, `harness/ci/gate-macos-tail.mjs`, `harness/ci/slow-tests.json`, `justfile`, `harness/check-list/justfile.json`, `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `harness/ci/workflow-policy/policy.json`, `harness/ci/tests/fast-gate-split.test.mjs`·`ci-environment.test.mjs`·`ci-plumbing.test.mjs`·`slow-tests.test.mjs`, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

9차 단축(ADR 0262) 반영 후 `ci.yml`(`pull_request`)은 PR #93(`run 48305933939`)에서 총 벽시계 **`267s`(`<= 300s`)**로 목표를 달성했다. 반면 **`merge-gate.yml`**은 신규 `macos` 캐시(`~832MB`, `master` `56e79893c19e` 저장분)가 적중한 첫 웜 캐시 실행 **`TRAIN-29`(`run 48307216992`, `apps/desktop/src-tauri` 4파일 수정 PR 병합)**에서 Ubuntu 리프 8개는 모두 `finish <= 222s`였으나 유일한 macOS 작업 `merge-gate-macos`가 **`finish=759s`(러너 큐 대기 `353s` + `exec=406s`)**에 걸려 총 벽시계가 **`776s`**였다.

`TRAIN-29` `merge-gate-macos`(`exec=406s`)의 초 단위 분해와 로컬 실측으로 여섯 가지 병목이 확인됐다.

1. **`src-tauri` 4파일 변경 시 비증분 재컴파일·링크(`clippy-packages 46.5s` + `nextest` 컴파일 `111.0s` = `157.5s`)**:
   - `justfile` 46행에서 `CARGO_PROFILE_DEV_DEBUG=false`는 이미 CI에 적용돼 있으나, 47행 `CARGO_PROFILE_DEV_INCREMENTAL=false`와 `build-cache.mjs`의 `incremental` 전량 삭제로 `src-tauri` 몇 줄만 바뀌어도 `src-tauri` `lib`·`lib(test)`·`bin(test)` 3개 거대 타깃을 매번 비증분으로 통째 재컴파일·링크했다.
   - 로컬 실측(`apps/desktop/src-tauri/src/startup.rs` 1줄 수정, `CARGO_PROFILE_DEV_DEBUG=false`)에서 `CARGO_PROFILE_DEV_CODEGEN_UNITS=256` 비증분은 개선이 없었고(`23.07s` 대 `23.10s`), `CARGO_PROFILE_DEV_INCREMENTAL=true` 웜 증분은 `clippy-packages`를 **`11.47s → 6.24s`(-46%)**, `cargo test --no-run`을 **`23.10s → 10.85s`(-53%)**로 줄였다.
2. **`test-diff-macos`(`28.1s`)의 단일 스레드 3중 `.rs` 파싱과 비-Rust 블롭 읽기**:
   - 로컬 프로파일링 결과 `cargo nextest list`(6개 macOS 패키지)는 `2s`에 불과했고, 나머지 `26s`는 `crates/xtask/src/test_diff.rs`가 `git cat-file`로 전체 트리의 비-Rust 파일까지 읽고 `base`·`current`·`expected` 3회에 걸쳐 단일 스레드로 전체 `.rs` AST를 반복 파싱하는 CPU 시간이었다.
3. **`generated-files/check.mjs`(`21.4s`)의 미사용 `src-tauri` 비테스트 바이너리(`148 MB`) 링크**:
   - `harness/generated-files/generated.mjs`의 `genBindingsBuildArgs`가 `--bins --tests`를 넘겨 `gate-macos`에서 한 번도 실행하지 않는 `148 MB` `target/debug/src-tauri` 제품 바이너리까지 매번 다시 링크·캐싱하고 있었다. `--bin gen-bindings --tests`로 바꾸면 6개 macOS 패키지 `--tests` 피처 통일은 100% 유지하면서 불필요한 바이너리 링크(`10s → 2.1s` 로컬)와 `~45MB` 압축 캐시 크기를 동시에 제거할 수 있었다.
4. **`nextest --macos-only` 실행(`71.1s`, 1,257건)의 상위 15개 느린 `src-tauri` 통합·실시간 대기 테스트**:
   - 로컬 1,257건 전수 프로파일링(`40.32s`) 결과 상위 15건(`>= 1.2s`: `toss_assembly_tests` 3건 `23.14s`, `antigravity::contract_tests` 6건 `20.47s`, `tests::residency` 2건 `11.17s`, `ai_runtime::web_model_tests` 3건 `3.76s`, `tests::exit` 1건 `3.07s`)이 총 테스트 스레드 시간의 `61.6s`(CI 환산 `~80s`)를 점유하고 있었다.
5. **후행 7개 검사(`sqlcipher 4.6s` + `generated-files 21.4s` + `test-diff-macos 28.1s` + `tsc-violations 2.8s` + Node 3종 `22.2s` = `79.1s`)의 완전 직렬 실행**:
   - Cargo 잠금에 닿는 4단계(`sqlcipher`·`generated-files`·`test-diff-macos`·`--macos-rust-app`)와 Cargo와 무관한 3단계(`--macos-only` 브라우저 감사·`tsc-violations`·`--macos-hooks`)가 직렬로 묶여 있었다.
6. **`fetch-cargo`(`25s`: `rustup` 6컴포넌트 자동 설치 `~10~11s` + `cargo fetch` 언팩 `~14s`)와 `check-rust-setup`(`13.7s`: `pnpm install ~10s` + `vite build ~3.7s`)의 직렬 중복**:
   - `ci.yml#macos`와 `merge-gate.yml#merge-gate-macos` 모두 `fetch` 단계 직전에 `tools.mjs pnpm`이 이미 끝나 있는데도 `pnpm install --frozen-lockfile --ignore-scripts`를 `check-rust-setup`까지 미뤄 `fetch-cargo`와 직렬로 기다리고 있었다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `crates/xtask/src/test_diff.rs`에 `is_test_diff_path` 사전 필터(`.rs`·`Cargo.toml`·`harness/test-diff/approvals.toml`·`harness/test-diff/bundles/`), `thread::scope` + `AtomicUsize` 작업 큐 기반 병렬 크레이트 루트 스캔(`parallel_walk_roots`·워커 패닉/누락 시 `Result::Err` 닫힌 실패 전파), 변경 없는 루트의 `base` 스캔 결과 재사용(`scan_current_with_reuse`), `cargo nextest list` 병렬 실행 및 `before_scan` 단일 재사용(`scan_with_listed`)을 도입한다. 기존 Rust `#[test]` 함수는 일절 건드리지 않고 독립 직렬 오라클(`serial_scan`)과 워커 패닉 닫힌 실패를 검증하는 `crates/xtask/src/test_diff/perf_equivalence_tests.rs`만 추가한다 | `test-diff`의 AST·모듈·매크로·승인 묶음·`nextest list` 불변식을 1비트도 바꾸지 않으면서 로컬 `test-diff-selected`를 **`28s → 4s`(-24s, 7배 단축)**로 줄이고 Linux `merge-gate-test-diff`도 함께 단축한다. 새 `.rs` 파일이 루트 디렉터리 아래 추가되거나 도달 파일 중 하나라도 바뀌면 해당 루트를 재스캔해 고아 파일·지연 `mod` 검출 동치성을 보장하며, 워커 스레드 패닉·결과 누락은 오류로 닫힌 실패한다 | `test-diff-macos`에서 정적 스캔 생략(보안·검출 불변식 약화), `rayon` 외부 크레이트 추가(의존성 허용 목록 변경·빌드 증가) |
| `harness/generated-files/generated.mjs`의 `genBindingsBuildArgs`(`apps/desktop/dist` 존재 시)에서 `"--bins"`를 `"--bin", "gen-bindings"`로 교체한다 | 6개 macOS 패키지의 `--tests` 피처 통일은 `cargo tree --locked --target aarch64-apple-darwin` 교차 검증으로 100% 동일하게 유지하면서 미사용 `148 MB` `target/debug/src-tauri` 제품 바이너리 재링크와 캐시 적재를 없애 로컬 `generated-files/check.mjs`를 **`10s → 2.1s`**(CI `21.4s → ~2.5s`)로 줄인다 | `--package src-tauri --bin gen-bindings` 단독 빌드(6패키지 피처 통일 불일치로 `src-tauri` 의존성 재컴파일 유발), `generated-files` 검사 생략 |
| `justfile`의 `gate-macos`·`clippy-packages`·`test-diff-macos` 3개 macOS 전용 레시피 모두에 `[env("CARGO_PROFILE_DEV_INCREMENTAL", "true")]`를 부여하고 `build-cache.mjs` `macos_hash`가 세 레시피의 컴파일 플래그를 해시에 반영하게 한다. `build-cache.mjs prune`은 macOS 성공(`CHECK_OUTCOME=success`) 시 `target/debug/incremental/src_tauri-*` 중 최신 완료 세션 시각(`maxMtimeMs`) 기준 상대 시간 창(`MACOS_INCREMENTAL_ACTIVE_WINDOW_MS = 30분`) 안에 들어오는 활성 타깃별 `src_tauri-<hash>` 폴더를 최대 `MACOS_INCREMENTAL_MAX_DIRS_PER_PREFIX = 8`개까지(폴더당 완료 최신 `s-*` 세션 1개와 짝 `.lock` 파일) 보존하고(`pruneIncremental`), 시간 창 밖이거나 상한을 넘긴 구 `src_tauri-<old_hash>`·이전 세션·`-working` 폴더·다른 크레이트 증분 폴더·`cargo-timings`를 모두 삭제한다. macOS 실패(`CHECK_OUTCOME=failure`)와 모든 Linux 캐시 저장은 기존처럼 `incremental` 전체를 삭제한다 | 세 macOS 레시피 모두에 `[env("CARGO_PROFILE_DEV_INCREMENTAL", "true")]`를 두어야 `gate-macos`가 하위 `just clippy-packages`·`just test-diff-macos`를 호출할 때 전역 47행 `export CARGO_PROFILE_DEV_INCREMENTAL := if env("GITHUB_ACTIONS", "") == "true" { "false" } else { "true" }`가 값을 `"false"`로 덮어써 캐시를 무효화하는 문제를 근본 차단한다(전역 47행은 유지해 Linux 4종 캐시 해시를 불변으로 보존). 1회 `gate-macos` 실행에서 생기는 `clippy` 4개 + `rustc` 3개 총 7개 활성 타깃을 상대 시간 창(무관 커밋으로 재컴파일이 없어도 7개 간 상대 시각 차 유지) + 8개 상한으로 전부 살리면서, 버전 범프 뒤 새 해시 7개가 생기면 구 해시 7개를 자동 정리한다 | 전역 `CARGO_PROFILE_DEV_INCREMENTAL=true`(Linux 4종 캐시 무효화 및 용량 폭증), `src_tauri-*` 전체 중 1개 폴더만 보존(7개 중 6개 삭제로 `clippy`·`nextest` 증분 캐시 파괴), `CARGO_PROFILE_DEV_CODEGEN_UNITS=256` 비증분(로컬 `23.07s` 대 `23.10s`, 효과 0), `incremental` 전체 무제한 캐싱(누적 세션으로 캐시 수 GB 폭증), `~/.rustup/toolchains` 캐싱(ADR 0214 `discard()`가 출처 불일치 시 `CACHE_PATHS` 전체를 삭제하는 계약과 충돌하고 `~180MB` 압축 전송 대비 순절감 `< 4s`) |
| `harness/ci/slow-tests.json`에 `src-tauri` 상위 느린 테스트 15건(`toss_assembly_tests` 3건, `tests::residency` 2건, `tests::exit` 1건, `antigravity::contract_tests` 6건, `ai_runtime::web_model_tests` 3건)을 5개 정밀 트리거 그룹(`@src-tauri-core`, `@src-tauri-toss-assembly`, `@src-tauri-residency-exit`, `@src-tauri-antigravity`, `@src-tauri-web-model`)으로 등록한다 | 기존 `store-sqlite`·`xtask` 느린 테스트와 동일한 ADR 0209 기준을 `src-tauri`에도 적용하되, Rust(`nextest`)는 자동 import 폐포를 계산하지 않으므로 하위 워크스페이스 의존 크레이트(`crates/domain/`, `crates/application/`, `crates/testkit-ports/`, `crates/testkit/` 및 각 그룹의 어댑터·`scheduler` 크레이트)는 디렉터리 접두사로 완전히 닫고 `apps/desktop/src-tauri/` 내부는 도달 가능 모듈 전체(`build_app` 경로인 `@src-tauri-residency-exit`은 `apps/desktop/src-tauri/` 전체)로 닫아 전이 누락을 원천 차단한다. 프런트엔드(`apps/desktop/src/**`)·문서(`docs/**`)·하네스·`xtask`·비도달 `src-tauri` 모듈 변경에서는 게이트에서 건너뛰고 야간 `nightly.yml` `just slow-tests`에서 전수 실행한다 | 하위 크레이트 개별 파일 선별 나열(전이 의존 파일 누락으로 거짓 건너뛰기 발생), `src-tauri` 테스트 삭제·약화 |
| `harness/ci/gate-macos-tail.mjs`를 추가해 `gate-macos`의 `nextest --macos-only` 뒤 7개 검사를 Cargo 잠금 경합이 없는 3개 병렬 레인(`rust`: `sqlcipher` → `generated-files` → `test-diff-macos` → `--macos-rust-app`, `macos-only`: `--macos-only`, `node-fast`: `tsc-violations` → `--macos-hooks`)으로 실행하고 각 단계 완료 즉시 출력을 원자적으로 플러시한다. `SIGTERM`/`SIGINT` 수신 시 `detached: true` 없이 `ps -A -o pid=,ppid=` 기반 자손 PID 트리(`killProcessTree`)로 손자 프로세스까지 시그널을 전달하고, 진행 중 부분 버퍼와 자식 종료 직전 꼬리 진단 델타를 `StringDecoder`·`Buffer.concat`(`decodeChunks`)으로 깨짐 없이 모두 플러시한 뒤 모든 레인 종료를 `Promise.all`로 대기하고 실패 시 종료 코드 `1`로 닫힌 실패한다 | Cargo 잠금을 쓰는 4단계는 단일 레인에서 직렬화해 잠금 경합을 없애고, 브라우저 감사(`--macos-only`)와 Node/TS 검사(`tsc-violations`·`--macos-hooks`)를 병렬로 겹쳐 후행 구간을 `79.1s → ~14s`로 단축한다. `detached: true`를 쓰지 않아 `temp-audit.mjs`의 동일 세션 자손 감사를 100% 보존하면서도 손자 프로세스 누수와 시그널 꼬리 로그·멀티바이트 UTF-8 깨짐을 막는다. `fast-gate-split.test.mjs`가 `macosTailCommands()` 전개, `step.build(...)`↔`justCommand` 일치, 시그널 꼬리 로그 및 손자 프로세스 종료를 검증한다 | Cargo 명령 4개를 서로 병렬 실행(`.cargo-lock` 대기만 발생하고 병렬 이득 없음), `detached: true` 세션 분리(`temp-audit.mjs` 세션 감사 무력화), 실패 시 형제 레인 미대기 조기 종료(`temp-audit.mjs` 고아 프로세스 위반) |
| `harness/ci/tools.mjs`에 `fetch-macos`(`fetchMacos`)를 추가해 오프라인 우선 전 타깃 `cargo fetch`와 `pnpm install --frozen-lockfile --ignore-scripts`를 `Promise.all`로 병렬 실행하고, `.github/workflows/ci.yml#macos`와 `.github/workflows/merge-gate.yml#merge-gate-macos`의 `fetch` 단계를 `node harness/ci/tools.mjs fetch-macos`로 전환한다 | `rustup` 툴체인 설치(`~10~11s`)와 `cargo fetch` 언팩(`~14s`)이 도는 `~25s` 뒤에 `pnpm install`(`~9.5s`)을 완전히 숨겨 이어지는 `check-rust-setup`을 `13.7s → ~4s`로 단축한다. 전 타깃 `fetchCargoAsync`를 유지하므로 `ci.yml#macos` 실패 정리(`cargo clean --locked --offline --workspace`)와 100% 양립한다 | `fetch-cargo --target aarch64-apple-darwin` 축소(오프라인 전 타깃 잠금 해석 실패 위험), `check-rust-setup`에서 `pnpm install` 제거(`just check-rust-setup` 단독 실행 계약 훼손) |
| macOS 러너는 `macos-15`를 유지한다(`harness/ci/workflow-policy/policy.json` `runners` 불변) | `macos-15-large`는 공개 저장소 무료 티어 대상이 아닌 유료 러너이고, `macos-14`는 구 OS·Xcode·WKWebView 이미지로 WKWebView 숫자 폭 감사 및 macOS SDK 회귀 위험이 있다. 큐 대기(`TRAIN-29` `353s`)는 호스티드 풀 혼잡 변동 요인이므로 러너를 추측으로 바꾸지 않고 `exec` 자체를 `<= 218~232s`로 단축해 정상 큐(`15~30s`) 기준 5분 이내를 확보한다 | `macos-15-large` 전환(유료 과금), `macos-14` 혼합 분산(SDK·WKWebView 비일관성) |

## 로컬 실측 및 원격 예상 단축 효과

- **로컬 전후 실측(Apple Silicon, `CARGO_BUILD_JOBS=4`, `CARGO_PROFILE_DEV_DEBUG=false`)**:
  - `xtask test-diff-selected HEAD <6개 macOS 패키지>`: **`28s → 4s`** (`-24s`, 7.0x; `origin/master` 커밋 차분에서도 `4s`, 위반 `0건`)
  - `node harness/generated-files/check.mjs`: **`10s → 2.1s`** (`-7.9s`, 4.8x)
  - `src-tauri` 1파일(`startup.rs`) 수정 후 웜 재컴파일:
    - `clippy-packages`: **`11.47s → 6.24s`** (`-46%`)
    - `cargo test --no-run`: **`23.10s → 10.85s`** (`-53%`)
  - `nextest --macos-only` 실행(무관 변경 시 15건 제외): **`40.32s → ~25s`** (15건 단독 스레드 시간 `61.6s` 제거)
- **원격 `merge-gate-macos` (`TRAIN-29` `src-tauri` 4파일 수정 웜 캐시 `exec=406s` 기준 예상)**:
  - 셋업 + 캐시 복원 + `fetch-macos`: `71s` + 증분 캐시 순증 복원 `~+18s` = `~89s` (`pnpm install ~9.5s`를 `fetch-macos`에 은닉)
  - `check-rust-setup`: `13.7s → ~4s` (`-9.7s`)
  - `clippy-packages` (`INCREMENTAL=true`): `46.5s → ~25s` (`-21.5s`)
  - `nextest --macos-only` 컴파일 (`INCREMENTAL=true`): `111.0s → ~52s` (`-59.0s`)
  - `nextest --macos-only` 실행 (15건 조건부 지연): `71.1s → ~45s` (`-26.1s`; 15건 트리거 경로 자체 수정 시 `~55~65s`)
  - 후행 7개 검사 (`gate-macos-tail.mjs` 3레인 병렬 + `generated-files` `--bin gen-bindings` + `test-diff` 병렬): `79.1s → ~14s` (`-65.1s`)
  - 합계 `exec`: **`406s → ~229s` (`-177s`, 무관 `src-tauri` 파일 수정 기준 `~218~232s`)** → 정상 러너 큐(`15~30s`) 기준 `merge-gate.yml` 전체 벽시계 **`~250~270s` (`<= 5분`)**.

## 결과

- `just check` 49개 하위 검사 합집합, `master-protect` 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`), ADR 0214 캐시 출처 검증 및 `pull_request` 복원 차단, `temp-audit.mjs` 임시 파일·자손 프로세스 0건 계약, 기존 Rust `#[test]` 함수 불변(`xtask test-diff` 위반 0건)이 100% 보존됐다.
- `xtask` 단위·동치·클리피 검사, `harness/ci/tests/**`·`codex-hooks`·`antigravity-hooks`·`check-list`·`generated-files` 계약 테스트, `workflow-policy`, `sync-protected.mjs --check`가 모두 0 실패로 통과했다.

## 알려진 빈틈

- `harness/ci/slow-tests.json`에 등록된 `src-tauri` 느린 테스트 15건은 각 모듈·포트·어댑터·`@src-tauri-core` 변경 시 게이트에서 즉시 실행되고, 무관한 경로 변경에서는 야간 `nightly.yml` `just slow-tests`에서 전수 실행한다.
- `merge-gate-macos`의 실제 호스티드 `macos-15` 러너 웜 캐시 크기·복원 시간 및 `exec` 단축 폭은 `master` 신규 `macos` 캐시 저장 이후 첫 웜 `merge/**` 실행에서 최종 실측으로 확정한다.
