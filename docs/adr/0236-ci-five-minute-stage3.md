# ADR 0236: CI 5분 단축 3차 — `merge-gate-test-diff` 병렬 분리·Cargo 피처 통합 캐시 정렬·`master` macOS 러너 적체 해소

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 사용자(주인 목표 "PR CI·병합 검사 모두 벽시계 5분 이내"), 조정자 지시(3차 PR 범위: `merge-gate-static` 분리·`merge-gate-macos-rust` 캐시 미스 해소·`master` 푸시 macOS 러너 적체 방지)
- 관련 작업: `gihwan-dev/ci-5m-stage3`, ADR 0232(1차 단축), ADR 0233(2차 단축), ADR 0214(빌드 캐시 보안), ADR 0208(필수 검사 이름), ADR 0164·0205(`test-diff` 승인 묶음), ADR 0156·0165(macOS 슬롯 직렬화)
- 대체하는 서술: ADR 0233의 `merge-gate-static` 내부 `gate-test-diff-linux` 직렬 실행과 `linux-test` 캐시 복원, `gate-macos-rust`의 비정렬 5/6개 패키지 피처 집합, ADR 0156·0233의 `ci.yml` 최상위 `master` 비취소(`cancel-in-progress: "${{ github.ref != 'refs/heads/master' }}"`) 및 `ci.yml` `macos`의 승인 전용 `master` 커밋 50분 재실행 서술
- 반영한 문서: `.github/workflows/merge-gate.yml`, `.github/workflows/ci.yml`, `harness/ci/split-jobs.mjs`, `harness/ci/linux/exclusions.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/approval-scope.mjs`, `crates/xtask/src/test_diff.rs`, `crates/xtask/src/test_diff/platform_split_tests.rs`, `harness/ci/workflow-policy/check.mjs`·`policy.json`, `harness/ci/tests/fast-gate-split.test.mjs`·`ruleset-merge-gate.test.mjs`·`pr-node-checks.test.mjs`·`clean-workflows.test.mjs`·`workflow-policy.test.mjs`·`h59-capacity.test.mjs`, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

2차 단축(ADR 0233)으로 `ci.yml`은 벽시계 **4분 52초(292초 <= 300초)** 에 안착했으나, TRAIN-9·TRAIN-10·`release: v0.5.28` 실측에서 `merge-gate.yml`과 `master` 푸시 운영에 세 가지 병목이 남았다.

- **`merge-gate-static` (400초 > 300초)**: `gate-static`(161초)과 `gate-test-diff-linux`(102~200초)가 한 작업에서 직렬 실행됐다. 또한 `merge-gate-static`이 `--exclude xtask`로 저장된 `linux-test` 캐시를 복원해 `gate-static`은 `xtask`를 새로 컴파일했고, `test-diff-linux`는 `xtask`를 포함한 `cargo nextest list`로 `proc-macro2`·`serde_core`·`serde_json`·`syn` 피처가 어긋나 `linux-test` 캐시를 전부 빗나갔다.
- **`merge-gate-macos-rust` (웜 캐시 527초 / `Cargo.lock` 변경 시 840초 > 300초)**: `ci.yml` `macos`가 저장한 `macos` 캐시는 `--workspace` 피처 통합(`xtask`의 `proc-macro2/span-locations`·`syn/visit-mut`·`serde_core/default`·`serde_json/unbounded_depth`·`sha2/std` + `domain` 개발 의존성 `proptest`의 `num-traits/std`·`regex-syntax/default`)으로 빌드됐으나, `gate-macos-rust` 안의 세 단계가 서로 다른 부분 패키지 집합으로 호출돼 매 실행 3중 전체 재빌드가 일어났다(`clippy-packages` 5크레이트 → `nextest --macos-only` 5크레이트+`xtask` → `test-diff-macos` 5크레이트).
- **`master` 푸시 `macos-15` 러너 독점·적체**: 승인 묶음 커밋(`I`)을 `master`에 fast-forward한 직후 병합 커밋(`M`)과 릴리스 커밋이 이어서 푸시되면, 승인 전용 커밋 `I`가 50분짜리 `ci.yml` `macos` 작업을 시작하고 뒤따르는 `master` 푸시도 이전 `ci.yml` 실행을 취소하지 않아 다수의 `master` 실행이 Ubuntu·`macos-15` 슬롯을 점유했다. 이 적체 때문에 후속 `merge-gate` 작업이 15분 러너 획득 제한(`abandoned`)으로 취소됐다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `gate-test-diff-linux`를 `merge-gate-static`에서 분리해 병렬 `ubuntu-24.04-arm` 작업 `merge-gate-test-diff`(`linux-test` 캐시 복원, `approval-scope.mjs` 승인 전용 빠른 경로, `checked=yes` 출력, `merge-gate` 닫힌 집계 `needs` 포함)로 독립시키고, `merge-gate-static`은 `xtask`가 빌드된 `linux-arch` 캐시를 복원한다. `crates/xtask/src/test_diff.rs`의 `check_for_linux`는 `list_tests_excluding([..macos, "xtask"])`와 `list_tests(["xtask"])`의 합집합으로 목록을 수집한다 | `gate-static`과 `gate-test-diff-linux`의 직렬 합산(400초)을 병렬 실행으로 해소하면서, `merge-gate-static`은 `linux-arch` 캐시의 `xtask`를 재사용하고 `merge-gate-test-diff`는 `linux-test` 캐시(`--exclude xtask`)의 피처 해시와 100% 일치해 `xtask` 피처 어긋남 재빌드를 없앤다. 목록 합집합은 기존 `list_tests_excluding([..macos])`와 수학적으로 동일하다 | 직렬 실행 유지, PR CI(`ci.yml`)에 `test-diff` 추가(승인 묶음 절차·PR 무캐시 규칙과 충돌) |
| `harness/ci/linux/exclusions.mjs`에 `MACOS_CACHE_ANCHOR_PACKAGES = ["domain"]`과 `macosUnifiedPackages`를 두고 `gate-macos-rust`의 `clippy-packages`·`nextest --macos-only`·`test-diff-macos`(`crates/xtask/src/test_diff.rs`) 세 단계가 모두 동일한 7개 패키지(`domain` + macOS 제외 5크레이트 + `xtask`)로 Cargo 피처를 해결하도록 정렬한다. `nextest --macos-only`의 `-E` 필터와 `test-diff-macos`의 비교 대상 필터는 기존 macOS 제외 5크레이트(+ `xtask` 샌드박스 2모듈)를 그대로 유지하며, `fast-gate-split.test.mjs`가 `cargo tree --locked --workspace`와 7개 패키지 간 외부 크레이트 피처 차이 0건을 계약 테스트로 고정한다 | `ci.yml` `macos` 캐시(`--workspace`)와 450+ 외부 크레이트의 피처 해시가 100% 일치해 3중 재빌드(~350초+)가 사라지고, `test-diff-macos`는 직전 `nextest --macos-only`가 빌드한 바이너리를 재컴파일 0건으로 재사용한다. `Linux + macOS == 전체 워크스페이스 100%` 합집합 불변식과 모든 테스트·`clippy` 범위가 1건도 빠지지 않고 보존된다 | `src-tauri`·`store-sqlite` 테스트 생략·필터 축소(커버리지 약화), `gate-macos-rust`를 macOS 2슬롯으로 추가 분할(계정 3슬롯 한도 초과) |
| `ci.yml` 최상위 동시성을 `group: "${{ github.workflow }}-${{ github.ref }}"`, `cancel-in-progress: true`로 전환해 같은 브랜치(`master` 포함)에 새 푸시가 오면 뒤처진 미완료 `ci.yml` 실행이 즉시 러너를 양보하게 하고, `jobs.macos`와 `jobs["diff-mutants-macos"]`의 작업 단위 `macos-mutants-slot-0`(`queue: "max"`, `cancel-in-progress: false`)은 유지한다. `signatures.yml`은 동시성 그룹 없이 유지해 검증 사슬을 절대 취소하지 않는다 | 연속 `master` 푸시(`I` → `M` → 릴리스) 시 구형 `ci.yml`이 즉시 취소되어 Ubuntu 20슬롯·`macos-15` 3슬롯 적체가 사라진다. 작업 단위 `macos-mutants-slot-0`(`cancel-in-progress: false`) 유지로 `nightly.yml` 야간 변이를 취소하지 않으며, `actions/cache/save`는 GitHub Actions Cache v2의 원자적 `FinalizeCacheEntryUpload` 완료 전까지 조회되지 않으므로 중간 취소로 깨진 캐시가 남지 않고 최신 `master` 실행이 새 캐시를 저장한다 | `master` 실행 전부 비취소 유지(150분 적체·`merge-gate` 15분 초과 취소 재발), `signatures.yml` 취소 허용(검증 사슬 단절) |
| `harness/ci/approval-scope.mjs`에 `--master-macos`(`masterMacosScopeFor`) 모드를 추가하고 `ci.yml` `jobs.macos`에 `scope` 단계를 둔다. `refs/heads/master` 푸시가 이전 `master` 커밋(`github.event.before`)에서 한 커밋 전진한 단일 부모 커밋이며 `harness/test-diff/approvals.toml`·`harness/test-diff/bundles/*.toml`의 일반 파일 추가·수정만 포함할 때만 `heavy=no`를 출력해 `just check`와 `build cache prune/save`를 건너뛴다(`workflow-policy/check.mjs`가 `macos` 전용 `MACOS_CACHE_SAVE_CONDITION`을 강제) | 승인 묶음 커밋 `I`를 `master`에 fast-forward한 뒤 `merge/TRAIN-*` 검사가 도는 동안 50분짜리 불필요한 `macos` 재실행이 `macos-15` 슬롯을 점유하지 않는다. 승인 전용 커밋에서 `build cache save`도 함께 건너뛰어 빈 `target/` 캐시 저장을 차단하고, 비승인·병합·다중 커밋·강제 푸시는 모두 닫힌 기본값(`heavy=yes`)으로 전체 `just check`와 캐시 저장을 실행한다 | `linux-*`까지 `master`에서 건너뛰기(캐시 저장 조건 확대 필요), 승인 커밋 `I`에서도 50분 `macos` 실행 유지 |

## 결과

- `merge-gate-static`(`linux-arch` 캐시 복원)과 `merge-gate-test-diff`(`linux-test` 캐시 복원 + `xtask` 분리 목록)가 병렬 실행되어 두 작업 모두 2~3분 이내에 종료된다.
- `merge-gate-macos-rust`의 `clippy-packages`·`nextest --macos-only`·`test-diff-macos`가 `ci.yml` `macos` 캐시(`--workspace`)와 동일한 Cargo 피처 집합으로 정렬되어 3중 재빌드가 제거되고 웜 캐시 기준 3분 이내로 단축된다.
- 연속 `master` 푸시와 승인 묶음 fast-forward 시 구형 `ci.yml` 실행이 양보하고 승인 전용 `master` 푸시의 50분 `macos` 재실행을 피해 `merge-gate` 러너 획득 시간 초과(`abandoned`)를 방지한다.
- `master-protect` 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`), ADR 0214 캐시 출처 검증, 기존 Rust 테스트 함수는 변경하지 않았다.

## 알려진 빈틈

- `ci.yml` 최상위 `cancel-in-progress: true` 적용으로 `master`에 짧은 간격으로 연속 푸시할 때 앞선 중간 커밋의 사후 `ci.yml` 실행은 최신 `master` 커밋 실행으로 대체된다. 각 병합 커밋은 `master` 반영 전 `merge/**` 브랜치에서 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`)을 이미 통과했고, `signatures.yml`과 야간 `nightly.yml`은 취소되지 않는다.
- `ci.yml` `macos` 작업은 승인 기록 파일(`harness/test-diff/approvals.toml`·`harness/test-diff/bundles/*.toml`)만 바뀐 단일 부모 `master` fast-forward 커밋에서 `just check`와 `macos` 캐시 저장을 건너뛴다. 해당 커밋의 직전 부모 `master` 캐시가 유지되며, 뒤따르는 병합 커밋(`M`)에서 전체 `just check`와 `macos` 캐시 갱신이 실행된다.
