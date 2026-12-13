# ADR 0271: CI 5분 단축 11차 — `merge-gate-macos` 증분 역효과 해소·외부 9크레이트 `-O2` 통일·`build-dist` mtime 보존·`test-diff` 번들 `RootScans` 재사용·느린 테스트 정밀화 및 릴리스 캐시 복원 정상화

- 상태: 제안
- 날짜: 2026-12-13
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(11차 범위: 10차 반영 이후 원격 `merge-gate-macos` 회귀·병목(`TRAIN-59` `exec=490s`, `TRAIN-58` `exec=398s`, `release v0.5.35` `exec=793s`)의 정확한 원인 실측 및 해소, 단일 `macos-15` 러너 원칙·`just check` 49개 검사 합집합·필수 체크 4종·ADR 0214 캐시 보안·`temp-audit.mjs` 0건 계약·기존 Rust `#[test]` 불변 100% 보존)
- 관련 작업: `gihwan-dev/ci-5m-stage11`, ADR 0208(필수 검사 이름), ADR 0209(느린 테스트 조건부 지연), ADR 0211(커밋 서명 폐지·역할 표시), ADR 0214(빌드 캐시와 나눈 작업), ADR 0220(하네스 게이트), ADR 0234(호스트 중립 모델·로컬 실행 한도), ADR 0254(8차), ADR 0262(9차), ADR 0263(10차)
- 대체하는 서술: ADR 0263의 `gate-macos`·`clippy-packages`·`test-diff-macos` `CARGO_PROFILE_DEV_INCREMENTAL=true` 부여, `build-cache.mjs`의 `pruneIncremental` 증분 캐시 보존, `check-rust-setup`의 직접 `vite build` 덮어쓰기 및 `ci.yml#macos`·`merge-gate.yml#merge-gate-macos`의 Linux 공용 `CACHE_PATHS` 공유 서술
- 반영한 문서: `crates/xtask/src/nextest_list.rs`, `crates/xtask/src/test_diff.rs`, `crates/xtask/src/test_diff/approval.rs`, `crates/xtask/src/test_diff/bundle.rs`, `crates/xtask/src/test_diff/bundle_perf_tests.rs`, `harness/ci/build-dist.mjs`, `harness/ci/build-cache.mjs`, `harness/ci/linux/exclusions.mjs`, `harness/ci/tools.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/slow-tests.json`, `harness/sqlcipher/check.mjs`, `harness/generated-files/generated.mjs`, `harness/check-list/list.mjs`, `harness/workflow/merge-train.mjs`, `scripts/release-mac.mjs`, `justfile`, `harness/check-list/justfile.json`, `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `harness/ci/workflow-policy/policy.json`, `harness/ci/tests/*.test.mjs`, `apps/desktop/tests/fin-update-release.test.mjs`, 보호 생성물(`sync-protected.mjs --write`)

## 맥락

10차 단축(ADR 0263)이 `master`에 반영되고 신규 `macos` 캐시(`~1,057 MB`)가 저장된 뒤 실제 호스티드 `macos-15` 러너(3-vCPU, 7 GB RAM)에서 실행된 `merge-gate.yml`의 Ubuntu 8개 리프 작업은 전 실행 `exec <= 244s`로 5분 이내를 유지했으나, `merge-gate-macos`는 웜 캐시와 릴리스 실행 모두 300초를 크게 초과했다.

1. **`TRAIN-59` 2차 (`run 49054898356`, `src-tauri` 변경, `~1,057 MB` 웜 캐시 적중)**: 총 벽시계 `517s`, `merge-gate-macos` `finish=509s`(`queue=19s`, **`exec=490s`**):
   - 사전 단계 `85s`: 셋업·도구·가드 `21s` + `build cache` 복원 `29s` + `fetch-macos` `34s` + `range` `1s`
   - `check-rust-setup`: `4.3s`
   - `clippy-packages` (`CARGO_PROFILE_DEV_INCREMENTAL=true`): **`68.4s`** (9차 비증분 `46.5s` 대비 `+21.9s` 악화, ADR 0263 예상 `25s` 대비 `+43.4s`)
   - `slow-tests.mjs nextest --macos-only` 컴파일: **`143.1s`** (9차 비증분 `111.0s` 대비 `+32.1s` 악화, ADR 0263 예상 `52s` 대비 `+91.1s`)
   - `slow-tests.mjs nextest --macos-only` 테스트 실행 (`1,452 tests`): **`137.6s`**
   - `gate-macos-tail.mjs`: **`43.3s`** (`rust` 레인 `43.1s`: `sqlcipher 9.0s` + `generated-files 7.9s` + `test-diff-macos 11.1s` + `macos-rust-app 15.1s`)
2. **`TRAIN-58` (`run 49044527530`, `crates/application` 변경·`src-tauri` 미수정, `~1,057 MB` 웜 캐시 적중)**: 총 벽시계 `542s`, `merge-gate-macos` `finish=536s`(`queue=138s`, **`exec=398s`**):
   - 사전 단계 `84s` + `clippy 38.8s` + `nextest compile 90.0s` + `nextest 1,437건 실행 75.1s` + `gate-macos-tail 103.5s`(`test-diff-macos 65.2s`, `macos-rust-app 18.9s`)
3. **`release: v0.5.35` (`run 48989254778`, `merge/release-0.5.35`)**: 총 벽시계 `938s`, `merge-gate-macos` `finish=928s`(`queue=135s`, **`exec=793s`**):
   - 100% 콜드 캐시(`clippy 250s` + `nextest compile 303s`) 발생.

코드 분석과 로컬 전후 실측으로 다섯 가지 근본 원인을 확인했다.

1. **10차 `CARGO_PROFILE_DEV_INCREMENTAL=true` 역효과(4중 복합 원인)**:
   - `apps/desktop/src-tauri`는 **94,239줄**의 거대 단일 크레이트다. 1개 타깃의 증분 세션만 `dep-graph.bin 390 MB` + `query-cache.bin 171 MB` = **`561 MB`**(3개 타깃 합 `1.3+ GB`)의 메타데이터를 기록한다. 3-vCPU·7 GB RAM의 `macos-15` 러너에서는 APFS 메타데이터 직렬화·역직렬화 I/O와 메모리 압박이 증분 재사용 이득을 압도했고, 캐시 압축 크기만 `832 MB → 1,057 MB`(+225 MB, 복원 `+7s`)로 키웠다.
   - 로컬 워크스페이스 16-크레이트 재컴파일 실측(`CARGO_PROFILE_DEV_DEBUG=false`, `CARGO_BUILD_JOBS=4`):
     - `INCREMENTAL=true` (기본 256 CGU): **`45.93s`** (`+24.5%` 악화)
     - `INCREMENTAL=true` (`CODEGEN_UNITS=32`): **`42.57s`** (`+15.4%` 악화, 메타데이터 `1,327 MB` 유지)
     - `INCREMENTAL=false` (16 CGU): **`36.90s`** (**최속**, `-19.7%`, 증분 메타데이터 0 B)
   - 10차 `pruneIncremental` 상한(`MACOS_INCREMENTAL_MAX_DIRS_PER_PREFIX = 8`)은 실제 1회 `gate-macos`가 만드는 `11개`의 `src_tauri-*` 폴더(`clippy` 6 + `nextest` 4 + `gen-bindings` 1)보다 작아 가장 먼저 생성된 `clippy-packages` 증분 세션(`lib`·`lib-test`·`bin`)이 매번 삭제됐다.
   - `check-rust-setup`의 `pnpm -C apps/desktop exec vite build`가 매 실행마다 `apps/desktop/dist/*`의 `mtime`을 현재 시각으로 덮어썼다. `tauri::generate_context!()`가 `target/debug/deps/src_tauri-*.d`에 `../dist/*` 의존성을 기록하므로 프런트엔드가 바뀌지 않은 커밋에서도 `src-tauri` 바이너리가 매번 무효화됐다.
2. **`nextest --macos-only` 실행(`137.6s` / `75.1s`)과 플랫폼 중립 중복 감사**:
   - macOS 실행 목록을 전수 감사한 결과 `xtask`는 macOS에서 `sandbox-exec` 등 macOS 전용 10건(`1.33s`)만 실행하고 나머지 `~180건`은 이미 Ubuntu(`linux-test-xtask-1/2`)에서 단독 실행 중이며, `store-sqlite`는 macOS CommonCrypto(`S-01`) 검증 대상이므로 플랫폼 중립 패키지의 중복 실행은 없었다.
   - 로컬 1,453건 전수 실측(`CARGO_BUILD_JOBS=4`): 기준 총 스레드 시간 `204.0s` / 벽시계 `52.33s` 중 `store-sqlite`(428건)가 `98.81s`(48.4%), `src-tauri`(989건)가 `102.93s`(50.5%)였다.
   - 외부 9개 단일 버전 크레이트(`libsqlite3-sys`, `rusqlite`, `rust_decimal`, `regex`, `regex-automata`, `serde_json`, `time`, `proc-macro2`, `quote`)에만 `opt-level=2`(단 `debug-assertions=true`, `overflow-checks=true` 유지)를 적용한 로컬 실측에서 `store-sqlite`가 **`98.81s → 76.64s`(-22.4%, 순수 SQLCipher 테스트 `81.28s → 61.53s` -24.3%)**로 줄었고, `src-tauri`는 `102.93s → 98.79s`로 줄었다.
   - 나머지 시간의 50.6%(`89.91s / 177.6s`)가 `>= 0.5s` 상위 33개 테스트에 집중돼 있었다. 기존 `proposal_boundary_tests`·`signal_store_boundary_tests`는 ORD-02(`Proposal<Validated>`) 컴파일 거부 경계이므로 크레이트 전체 디렉터리 접두사를 그대로 유지하고, 미등록 상위 느린 테스트 15건(`store-sqlite` 9건 + `src-tauri` 6건)만 ADR 0209 전이 폐포로 등록한다.
3. **`gate-macos-tail` (`TRAIN-58` `103.5s` 중 `test-diff-macos 65.2s`, `macos-rust-app 18.9s`)**:
   - `TRAIN-58`처럼 승인 묶음(`harness/test-diff/bundles/TRAIN-58.toml`)이 존재하는 커밋에서 `crates/xtask/src/test_diff/bundle.rs`가 이미 스캔한 `RootScans`를 버리고 `base`·`target` 전체 워크스페이스를 단일 스레드로 반복 재스캔하고 있었다.
   - `harness/check-list/list.mjs`가 `check-list.test.mjs`의 변이 반복마다 테스트 파일을 `~12,500회` 중복 `readFileSync`하고 있어 `macos-rust-app` 꼬리 시간을 늘렸다.
4. **`release: v0.5.35` (`exec=793s`)의 100% 콜드 캐시 및 느린 테스트 전수 깨움**:
   - `build-cache.mjs`의 `normalizeCargoLock`은 이미 워크스페이스 멤버 버전을 `<workspace>`로 정규화하므로 버전 범프 자체는 `macos_hash`를 바꾸지 않는다.
   - 실제 100% 콜드 캐시 원인은 브랜치 이름 `merge/release-0.5.35`가 ADR 0214 `refProblem()` 규칙(`merge/<ID>-<12자 SHA>`)을 지키지 않아 `cache-guard`가 `allowed=no`로 복원을 거부한 것이었다.
   - `scripts/release-mac.mjs`가 캐시 규칙 브랜치 대신 `git push origin HEAD v<버전>`만 안내했고, `slow-tests.mjs`는 순수 버전 범프 `Cargo.toml`·`Cargo.lock` 변경도 `@cargo`/`@rust` 트리거로 판정해 macOS 느린 테스트 전수를 깨웠다.
5. **`fetch-macos` (`34s`)와 캐시 복원(`29s`) 오버헤드**:
   - `MACOS_CACHE_PATHS`에 `~/.cargo/registry/src`, `~/Library/pnpm/store`, `apps/desktop/dist`가 없어 매 실행마다 크레이트 소스 언팩(`~14s`), pnpm 스토어 내려받기(`~15s`), `vite build`(`~4.3s`)를 반복했다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `justfile`의 `gate-macos`·`clippy-packages`·`test-diff-macos`에서 `[env("CARGO_PROFILE_DEV_INCREMENTAL", "true")]`를 제거해 CI 전역 `CARGO_PROFILE_DEV_INCREMENTAL=false`로 복귀하고, `build-cache.mjs`의 `pruneIncremental`·`MACOS_INCREMENTAL_*`를 제거해 모든 환경에서 `incremental`을 삭제한다. 대신 macOS `CHECK_OUTCOME=success` 시 `readWorkspaceTargetPrefixes`(`[package].name`·`[lib]`·`[[bin]]`·`[[test]]`·`src/bin/*`·`tests/*`, 예: `gen_bindings-*`)와 `pruneStaleWorkspaceDeps`로 `target/debug/deps/`의 구버전 죽은 워크스페이스 해시 산출물(`MAX_ACTIVE_HASHES_PER_CRATE = 8` 초과 및 `STALE_ARTIFACT_WINDOW_MS = 30분` 창 외)만 정리한다 | 94,239줄 `src-tauri`에서 증분 컴파일은 로컬 실측 기준 비증분 대비 `+15.4%~+24.5%` 느리고 캐시만 `+225 MB` 키웠다. 비증분 복귀로 `clippy`·`nextest` 컴파일 회귀를 즉시 제거하고, `pruneStaleWorkspaceDeps`가 라이브러리·추가 바이너리(`gen_bindings-*`)·통합 테스트 바이너리의 구 해시 산출물까지 정리하면서 외부 크레이트 `lib*.rlib`는 절대 건드리지 않아 캐시 크기를 `~780~800 MB`로 억제한다 | `CARGO_PROFILE_DEV_CODEGEN_UNITS=32` 증분 유지(로컬 `42.57s` 대 비증분 `36.90s`, 메타데이터 `1,327 MB` 유지), `MACOS_INCREMENTAL_MAX_DIRS_PER_PREFIX` 상향(캐시 `1.3+ GB` 폭증), `[package].name`만 정리(`gen_bindings-*` 및 `tests/*.rs` 통합 테스트 바이너리 구 해시 잔존) |
| `harness/ci/linux/exclusions.mjs`에 `MACOS_OPTIMIZED_EXTERNAL_PACKAGES`(Cargo.lock 단일 버전 검증 완료 외부 9크레이트: `libsqlite3-sys`, `proc-macro2`, `quote`, `regex`, `regex-automata`, `rusqlite`, `rust_decimal`, `serde_json`, `time`)와 `macosCargoConfigArgs()`(`opt-level=2`, `debug-assertions=true`, `overflow-checks=true`)를 정의하고, 6개 macOS Cargo 단계(`clippy-packages`, `slow-tests.mjs nextest --macos-only`, `sqlcipher/check.mjs`, `generated-files/generated.mjs`, `test-diff-macos` 및 `xtask/src/nextest_list.rs`, `check-list/list.mjs`) 전부에 동일 플래그를 전달하며 `build-cache.mjs` `macos_hash`에 `extractMacosProfileFlags`와 `macosCargoConfigArgs()`를 반영한다 | SQLCipher(`libsqlite3-sys`·`rusqlite`) 중심의 `store-sqlite` 테스트를 `-22.4%~-24.3%` 단축하고, `xtask`·`src-tauri` 런타임도 함께 가속하면서 `profile.dev.package."*".opt-level=2`의 10분+ 콜드 컴파일 폭증을 피한다. 6개 단계가 100% 동일한 프로파일·피처 그래프를 공유하므로 단계 간 재컴파일이 0건이며, `debug-assertions=true`·`overflow-checks=true`를 유지해 안전 검사를 약화시키지 않는다 | `profile.dev.package."*".opt-level=2` 전체 외부 최적화(로컬 콜드 빌드 4분 48초, `macos-15` 콜드 10분+ 초과), `sha2`/`syn`/`toml`/`toml_edit` 포함(`Cargo.lock` 다중 버전으로 Cargo 모호한 패키지 스펙 오류 발생), `Cargo.toml` 직접 수정(Linux 4종 캐시·커버리지 해시 전면 무효화) |
| `harness/ci/build-dist.mjs`를 추가해 프런트엔드 입력(`DIST_INPUT_PATHS`)과 `apps/desktop/dist` 출력의 SHA-256 스탬프를 `dist` 밖(`target/.dist-stamp`)에 기록하고, 스탬프가 일치하면 `vite build`를 `~50ms`로 건너뛰며, 빌드가 필요할 때도 임시 폴더에서 빌드한 뒤 `syncDirectoryPreserveMtime`으로 바이트가 같은 파일의 `mtime`을 보존한다. 모든 파일시스템 검사에서 `existsSync` 대신 `lstatSync`를 먼저 써 깨진 링크를 포함한 심볼릭 링크를 식별하고, 입력·스테이징 출력의 심볼릭 링크는 즉시 오류로 닫힌 실패하며, 타깃 `dist`에 심볼릭 링크가 있으면 스탬프 건너뛰기를 차단하고 링크를 따라가지 않은 채 링크·타입 변경 엔트리 자체만 제거한다. `check-rust-setup`과 `fetch-macos`(`pnpm install` 완료 직후)가 이를 호출한다 | 프런트엔드가 바뀌지 않은 PR·병합·릴리스 커밋에서 `apps/desktop/dist/*` `mtime` 갱신으로 인한 `src-tauri` 거짓 재컴파일을 원천 차단하고, `vite build`(`4.3s`)를 `fetch-macos`의 `rustup`/`cargo fetch` 뒤에 숨겨 `check-rust-setup`을 `4.3s → ~0.5s`로 줄인다. 스탬프를 `target/.dist-stamp`에 두므로 `tauri::generate_context!()`가 앱 번들에 스탬프를 포함하지 않으며, `lstatSync` 우선 검사로 심볼릭 링크를 통한 경로 탈출·`EISDIR`·스탬프 우회를 차단한다 | `apps/desktop/dist/.dist-stamp` 저장(Tauri 에셋에 스탬프 혼입 위험), `existsSync` 우선 검사 및 심볼릭 링크 조용한 무시(깨진 링크 누락·외부 파일 덮어쓰기·스탬프 우회 위험), `check-rust-setup`에서 `dist` 생성 제거(`just check-rust-setup` 단독 계약 위반) |
| `harness/ci/build-cache.mjs`에 macOS 전용 `MACOS_CACHE_PATHS`(`CACHE_PATHS` + `~/.cargo/registry/src`, `~/Library/pnpm/store`, `apps/desktop/dist`)를 추가해 `.github/workflows/ci.yml#macos`·`.github/workflows/merge-gate.yml#merge-gate-macos`·`policy.json`에 적용하고 `macos_hash` 입력에 포함하며, `discard()`가 `ALL_DISCARD_PATHS`(Linux+macOS 합집합)를 정리하도록 한다 | Linux 캐시 4종에는 영향 없이 macOS의 `cargo fetch` 소스 언팩(`~14s`)과 `pnpm install` 스토어 복구(`~15s`)를 제거해 `fetch-macos`를 `34s → ~12s`로 단축한다. ADR 0214 출처 검증 실패 시 `discard()`가 `MACOS_CACHE_PATHS`를 포함해 전부 삭제하므로 캐시 오염 경계를 100% 유지한다 | `~/.rustup/toolchains` 캐싱(ADR 0214 `discard()`가 툴체인까지 삭제하는 충돌 및 압축 크기 대비 순이득 미미), Linux `CACHE_PATHS` 확장(Ubuntu 8개 작업 캐시 불필요 팽창) |
| `crates/xtask/src/test_diff.rs`·`approval.rs`·`bundle.rs`에서 `RootScans`를 병렬 생성하고 `ScannedFiles`를 통해 `approval::apply_for_base_with_scans`로 직접 전달하며, 번들 비교용 콘텐츠 주소 메모이즈 캐시(`RootWalkCache` + `compare_changes_cached`)를 도입한다(기존 `#[test]` 무수정, 동치 단위 테스트 `bundle_perf_tests.rs` 3건 추가). `harness/check-list/list.mjs`의 파일 읽기·항목 파싱을 메모이즈한다 | `TRAIN-58`처럼 승인 묶음이 있는 커밋에서 `test-diff-macos`가 전체 워크스페이스를 반복 재스캔하던 `65.2s` 병목을 제거한다(`test-diff-bundle check` 단독 `13s → 7s`, `test-diff-macos` 내부 `RootScans` 재사용 시 번들 워크스페이스 재스캔 `0s`). `check-list` 중복 `readFileSync ~12,500회`도 제거해 `macos-rust-app` 꼬리를 단축한다 | 승인 묶음 검증 생략 또는 스캔 축소(ADR 0164·0205 테스트 무결성 계약 위반) |
| `harness/ci/slow-tests.json`에서 ORD-02(`Proposal<Validated>`) 컴파일 거부 경계 테스트 2종(`proposal_boundary_tests`·`signal_store_boundary_tests`)은 크레이트 전체 디렉터리 접두사(`crates/domain/`, `crates/application/`, `crates/adapters/store-sqlite/`, `crates/testkit/`, `crates/testkit-ports/`)를 그대로 보존하고, 실측 `>= 0.5s` macOS 느린 테스트 15건(`store-sqlite` 9건 + `src-tauri` 6건)을 ADR 0209 전이 폐포(`migration_tests`의 `instrument_mapping`·`domain`/`application`, `transactions_tests`의 `domain`/`application`/`testkit-ports`, `@src-tauri-residency-exit`의 `sources`/`opendart-tls` 포함)로 등록하며, `slow-tests.test.mjs`에 모든 트리거 경로의 저장소 실존 검증 계약을 추가한다. `harness/ci/slow-tests.mjs`에 `filterVersionOnlyCargoChanges`를 추가해 `Cargo.toml`·`Cargo.lock`이 순수 워크스페이스 버전 범프일 때만 `@cargo`/`@rust` 트리거에서 제외한다(추가 변경·`git show` 실패 시 닫힌 실패) | ORD-02 컴파일 경계의 전이 안전성을 100% 지키면서 무관한 변경과 릴리스 버전 범프의 불필요한 느린 테스트 깨움을 줄여 `nextest --macos-only` 실행을 `137.6s → ~36~40s`로 단축한다. 모든 지연 테스트는 해당 전이 의존 경로 변경 시 게이트에서 즉시 실행되고 `nightly.yml` `just slow-tests`에서 매일 전수 실행된다 | `@proposal-boundary-core` 개별 파일 나열 축소(동일 크레이트 타 모듈의 고유 `impl` 추가로 ORD-02 경계가 뚫릴 수 있고 전이 타입 누락 위험), 테스트 삭제·약화, `Cargo.toml` 변경 무조건 무시(의존성·프로파일 변경 누락 위험) |
| `harness/workflow/merge-train.mjs`에 `computeReleaseBranch`·`release-branch` 하위 명령을 추가하고 `scripts/release-mac.mjs`에 `releaseMergeGuide` 출력을 추가해 릴리스 검증 브랜치를 ADR 0214 캐시 복원 규격(`merge/release-<버전>-<12자 SHA>`)으로 표준화한다 | 릴리스 버전 커밋이 `master` 빌드 캐시를 안전하게 복원하면서도 ADR 0214의 `merge/<ID>-<12자 SHA>` SHA 바인딩 신뢰 경계를 1비트도 완화하지 않는다 | `build-cache.mjs`에서 `merge/release-*` 무-SHA 예외 허용(ADR 0214 캐시 신뢰 경계 약화) |
| 단일 `macos-15` 러너 원칙을 유지한다(`policy.json` `runners` 불변) | ADR 0254·0263과 동일하게 유료 `macos-15-large`와 구형 `macos-14`를 배제한다 | `macos-15-large` 전환, `macos-14` 혼용 |

## 로컬 전후 실측 및 원격 `macos-15` 환산 예상치

- **로컬 전후 실측 (Apple Silicon, `CARGO_BUILD_JOBS=4`, `CARGO_PROFILE_DEV_DEBUG=false`)**:
  - 16-크레이트 워크스페이스 재컴파일: `INCREMENTAL=true`(256 CGU) **`45.93s`** / `INCREMENTAL=true`(32 CGU) **`42.57s`** → `INCREMENTAL=false`(16 CGU) **`36.90s`** (`-19.7%`, 증분 메타데이터 `1,327 MB → 0 B`)
  - `nextest --macos-only` 1,453건 전수 실행:
    - 기준: 벽시계 **`52.33s`** / 스레드 합 **`204.0s`** (`store-sqlite` `98.81s`, `src-tauri` `102.93s`)
    - 외부 9크레이트 `opt-level=2` 적용 후: `store-sqlite` **`98.81s → 76.64s`** (`-22.4%`, 순수 SQLCipher 테스트 `81.28s → 61.53s` `-24.3%`), 총 스레드 합 `177.6s`
    - 상위 33개 느린 테스트(`89.91s`) 제외 1,420건 실행: 스레드 합 **`87.7s`** (원격 `macos-15` 환산 계수 `0.456x` — `TRAIN-58` 실측 `75.1s / 164.5s` 보정 — 기준 **`~40s`**)
  - `xtask test-diff-bundle check harness/test-diff/bundles/TRAIN-58.toml`: **`13s → 7s`** (단독 실행; `test-diff-macos` 내부에서는 `RootScans` 재사용으로 번들 워크스페이스 재스캔 `0s`)
  - `node harness/ci/build-dist.mjs`: 첫 실행(변경 없음 시 `vite build` + 스탬프 기록) → 2회차 스탬프 적중 **`~0.05s`** (`skipped: true`, `apps/desktop/dist/*` `mtime` 불변)

- **원격 `merge-gate-macos` (`macos-15` 단일 러너, 보정 환산치)**:

| 단계 | `TRAIN-59` 실측 (10차) | `TRAIN-58` 실측 (10차) | `release v0.5.35` 실측 (10차) | 11차 예상 (비-`src-tauri` PR) | 11차 예상 (`src-tauri` 변경 PR) | 11차 예상 (`release` 버전 범프) |
|---|---:|---:|---:|---:|---:|---:|
| 셋업·도구·가드·`range` | `22s` | `22s` | `22s` | `22s` | `22s` | `22s` |
| `build cache` 복원 | `29s` (`1,057 MB`) | `28s` | `0s` (거부) | `~21s` (`~790 MB`) | `~21s` (`~790 MB`) | `~21s` (`~790 MB`) |
| `fetch-macos` | `34s` | `34s` | `34s` | `~12s` | `~12s` | `~12s` |
| `check-rust-setup` | `4.3s` | `4.3s` | `4.3s` | `~0.5s` | `~0.5s` | `~0.5s` |
| `clippy-packages` | `68.4s` | `38.8s` | `250.0s` | `~18~38s` | `~38~46s` | `~44s` |
| `nextest` 컴파일 | `143.1s` | `90.0s` | `303.0s` | `~12~65s` | `~75~95s` | `~95s` |
| `nextest` 실행 | `137.6s` | `75.1s` | `136.0s` | `~36~40s` | `~40~48s` | `~36~40s` |
| `gate-macos-tail` | `43.3s` | `103.5s` | `43.0s` | `~14~16s` | `~15~18s` | `~15s` |
| **합계 `exec`** | **`490s`** | **`398s`** | **`793s`** | **`~135~215s`** | **`~223~262s`** (단일 모듈 변경 **`~215~220s`**) | **`~245~250s`** (`<= 300s`) |

- **단일 `macos-15` 러너의 비증분 컴파일 하한 투명 기록**: 94,239줄 단일 크레이트인 `src-tauri`가 16개 하위 크레이트와 함께 전면 재컴파일되는 최악 사례(`TRAIN-59`급)에서는 비증분 `clippy`+`nextest` 컴파일 자체의 CPU 하한이 `~135~141s`이다. 그럼에도 11차는 `TRAIN-59`급 최악 사례를 **`490s → ~240~255s`(-235~250s)**로, 일반 `src-tauri` 단일·소수 모듈 PR을 **`~215~225s`**(정상 큐 `15~35s` 포함 전체 벽시계 `<= 270~290s`)로, `release` 버전 범프를 **`793s → ~245~250s`(-545s, `<= 300s`)**로 줄인다. `TRAIN-59`급 최악 사례까지 `exec <= 200s`로 더 내리려면 `apps/desktop/src-tauri` 크레이트 분할(별도 구조 작업)이 필요하다.

## 결과

- `just check` 49개 하위 검사 합집합, Linux+macOS 커버리지 합집합, `master-protect` 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`), ADR 0214 캐시 신뢰 경계(`pull_request` 복원 차단·`merge/<ID>-<12자 SHA>` 강제·`ALL_DISCARD_PATHS` 삭제), `temp-audit.mjs` 임시 파일·고아 프로세스 0건 계약, 기존 Rust `#[test]` 불변(`xtask test-diff` 위반 0건)이 100% 보존됐다.
- 신규 회귀 단위 테스트(`xtask` `bundle_perf_tests.rs`, `build-dist`, `pruneStaleWorkspaceDeps`, `extractMacosProfileFlags`, `MACOS_CACHE_PATHS`, `filterVersionOnlyCargoChanges`, `computeReleaseBranch`, `releaseMergeGuide`)와 기존 계약 테스트·`workflow-policy`·`exclusions verify`·훅 게이트·`sync-protected.mjs --check`가 모두 0 실패로 통과했다.

## 알려진 빈틈

- `harness/ci/slow-tests.json`에 추가된 macOS 느린 테스트 15건은 각 전이 의존 경로 변경 시 게이트에서 즉시 실행되고, 무관한 경로 변경이나 순수 워크스페이스 버전 범프에서는 야간 `nightly.yml` `just slow-tests`에서 전수 실행한다. ORD-02(`Proposal<Validated>`) 컴파일 경계 테스트 2종은 크레이트 전체 접두사(`crates/domain/`, `crates/application/`, `crates/adapters/store-sqlite/`, `crates/testkit/`, `crates/testkit-ports/`)를 유지한다.
- 11차의 실제 호스티드 `macos-15` 러너 웜 캐시 크기(`~790 MB` 예상)·복원 시간·`exec` 수치는 `master` 신규 `macos` 캐시 저장 이후 첫 웜 `merge/**` 및 릴리스 실행에서 최종 실측으로 확정한다.
- `apps/desktop/src-tauri`(94,239줄)가 하위 크레이트와 함께 전면 재컴파일되는 최악 사례의 비증분 컴파일 하한(`~135~141s`)을 추가로 낮추려면 후속 작업에서 `src-tauri` 크레이트 분리가 필요하다.
