# ADR 0209: 병합 게이트의 느린 하네스 자기 검사를 경로 기반으로 고르고 나머지는 예약 실행으로 옮긴다

- 상태: 제안
- 날짜: 2026-12-05
- 결정한 사람: 사용자(2026-12-05 지시: "기존 테스트 자체도 빠르게 돌 수 있게 개선하고, 그럼에도 오래 걸릴 수밖에 없는 테스트는 특정 시간에만 돌게 하자"), 구현 담당
- 관련 작업: 병합 검사(macOS `just check`) 시간 단축
- 반영한 파일: `harness/ci/slow-tests.json`, `harness/ci/slow-tests.mjs`, `harness/ci/tests/slow-tests.test.mjs`, `justfile`, `harness/check-list/{justfile.json,steps.json,list.mjs}`, `.github/workflows/nightly.yml`, `harness/ci/workflow-policy/policy.json`, `crates/xtask/src/test_runner_tests.rs`, `docs/harness.md`, 아래 "테스트를 빠르게 한 것" 표의 테스트 파일

## 맥락

병합 브랜치의 macOS `just check`가 약 58~80분 걸렸다(merge/pr27-2 실측 80분). 시간은 대부분 테스트 실행이었다.

| 단계 | 실측(merge/pr27-2, macos-15 3코어) |
|---|---|
| `node --test 'apps/desktop/tests/*.test.mjs'` | 28분 |
| `node --test 'harness/ci/tests/*.test.mjs'` | 6분 |
| `cargo nextest run --workspace --locked` | 23분(테스트 합계 63분, 그중 xtask 42분) |
| `coverage-check` | 8분 |

느린 테스트는 대부분 하네스의 자기 검사였다. 규칙·목록 원소를 하나씩 빼며 전체 사례를 다시 돌리거나(변이 자기 검사), 실제 도구(tsc, ESLint, Storybook, cargo-mutants, cargo)를 처음부터 띄웠다. 이런 테스트가 보는 것은 대부분 제품 코드의 옳고 그름이 아니라 하네스 자체(규칙이 최소한인지, 검사기가 실제 도구와 맞물리는지)다. 제품 코드만 바뀐 병합에서 매번 돌리면 시간이 많이 든다. 단, 일부는 실제 저장소를 증인으로 쓰므로 제품 코드에도 결과가 달린다(아래 "실제 저장소를 증인으로 쓰는 최소성 검사").

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 테스트가 같은 것을 검사하면서 덜 일하게 고친다(아래 표) | 사용자 지시 1항. 단언과 검사 범위는 그대로 둔다 | 사례 수 줄이기, 단언 약하게 하기 |
| 느린 테스트 목록 `harness/ci/slow-tests.json`을 두고 `harness/ci/slow-tests.mjs`가 게이트에서 고른다. 목록의 테스트는 그 테스트 파일, 목록의 경로(`triggers`), 그 테스트 파일과 경로 안 모듈이 따라가는 로컬 import, 목록·실행기 자신이 `base`와 비교해 바뀌었을 때만 게이트에서 돈다. 나머지 테스트는 전부 그대로 돈다 | 하네스 파일이 바뀐 병합에서는 그 하네스의 자기 검사가 게이트에서도 돈다(사용자 지시 2항의 경로 기반 선택). 제품 코드만 바뀐 병합에서는 빠진다 | nextest `default-filter`(`.config/nextest.toml`): 경로를 볼 수 없고 source-check가 프로필 키를 막는다. 테스트 안에서 `skip` 옵션: `guard/no-test-skip`이 막고, 기준 커밋을 모른다 |
| `base`가 비었거나 `git diff`가 실패하면 목록의 테스트를 모두 돈다 | 고르기를 못 하면 닫힌 쪽(전부 실행)으로 간다 | 실패를 무시하고 빼기 |
| Node 테스트의 경로 조건은 실행기가 자동으로 넓힌다. 테스트 파일과, `triggers` 경로 안의 `.mjs`·`.js` 모듈(테스트가 자식 프로세스로 띄우는 검사기)에서 시작해 `./`·`../` import를 끝까지 따라가고, 닿은 파일을 모두 경로 조건에 더한다. import 목록은 V8 파서(`vm.SourceTextModule`, 자식 `node --experimental-vm-modules`)로 읽으므로 문자열 안의 `import` 글자는 import로 보지 않는다. 파일을 읽거나 해석하지 못하거나, 상대 경로 import가 저장소 밖이거나 없는 파일을 가리키거나, 패키지도 `node:`도 아닌 지정자(절대 경로, `file:`, `#`)이면 그 테스트를 게이트에서 돈다 | 도우미(`paths.mjs`, `ds-runtime-environment.mjs`, `workflow-policy/check.mjs`)를 손으로 적은 목록은 빠뜨렸고, 그 도우미만 바뀐 병합에서는 느린 테스트가 하나도 고르지 않았다(리뷰 재현). 손 목록 대신 import를 따라가면 새 도우미도 저절로 들어간다 | 손으로 도우미 경로 적기: 다시 빠진다. 정규식으로 import 찾기: 테스트 안의 예제 문자열을 import로 오인한다 |
| 계산된 경로의 동적 `import()`, 파일 읽기(`readFileSync`·`cpSync`), 자식 프로세스로 띄우는 경로 밖 스크립트는 따라가지 않는다. 이런 의존은 `triggers`에 적는다(예: DS07이 복사하는 루트 `package.json`·`pnpm-workspace.yaml`·`design/fonts/`, Vitest 테스트가 동적으로 읽는 `vitest.config.mjs`) | 정적 분석으로 알 수 없다. 남는 빈틈은 밤 실행이 잡는다 | 동적 `import(`가 보이면 늘 고르기: 예제 문자열에도 걸려 거의 모든 테스트가 늘 돈다 |
| 목록의 각 테스트가 실제로 있는지(Node는 `test("이름"`, Rust는 `#[test] fn 이름()`)를 실행기가 매번 확인하고, 없으면 실패한다 | 테스트 이름이 바뀌어 목록이 조용히 비는 것을 막는다 | 확인 없이 패턴만 넘기기 |
| `just slow-tests`(새 레시피)가 `temp-audit.mjs` 아래에서 `slow-tests-audited`를 돌려 목록의 테스트만 돌린다. `nightly.yml`에 `macos`와 따로 떨어진 `slow-tests` 작업(macos-15, 작업 제한 120분, `macos`와 같은 조건)을 두고 `notify`가 둘 다 기다린다. `macos` 작업 제한은 90분 그대로다 | 게이트에서 빠진 테스트도 매일 밤 돈다. `just check`가 실패한 밤에도 느린 테스트 결과가 따로 나온다. 옮긴 테스트도 게이트와 같은 임시 폴더·자식 프로세스 누수 감사를 받는다. 실패하면 기존 `notify`가 이슈를 열고 감시 자동화가 고친다 | `macos` 작업에서 `just check` 다음 단계로 돌리기: check가 실패한 밤에는 돌지 않아 회귀가 가려진다. 주간 실행만: 실패를 늦게 안다 |
| `slow-tests.test.mjs`가 `just check`의 실행기 줄(`slow-tests.mjs {{quote(base)}} …`)과 `slow-tests-audited`의 `--only-slow` 줄이 같은 글롭·nextest를 덮는지 확인한다 | 한쪽 글롭만 바뀌어 밤 실행이 어떤 묶음을 빠뜨리는 것을 막는다 | 확인 없음 |
| `test_runner_tests.rs`의 `check_runs_nextest_coverage_and_test_diff`가 기대하는 줄을 `cargo nextest run --workspace --locked`에서 `node harness/ci/slow-tests.mjs {{ quote(base) }} nextest`로 바꾼다 | 실행기가 같은 `cargo nextest run --workspace --locked`에 `-E 'not (...)'`만 더한다. 이것은 `slow-tests.test.mjs`가 검사한다 | 기존 줄 유지(경로 기반 선택을 할 수 없다) |
| `harness/check-list/list.mjs`의 `runnerGlobs`가 `node harness/ci/slow-tests.mjs {{quote(base)}} node '<글롭>'` 줄도 러너로 읽는다 | 모든 테스트 파일이 러너에 닿는지 보는 기존 검사를 그대로 유지한다 | 검사 제외 |

`guard/no-test-skip`(테스트 코드 안에서 건너뛰기 금지)은 그대로 둔다. 건너뛰기는 실행기 한 곳에서, 이 ADR의 목록에 적힌 테스트만, 경로 조건으로만 한다.

## 실제 저장소를 증인으로 쓰는 최소성 검사

`raw_types::tests::removing_any_data_element_breaks_some_test`, `disable_control::tests::removing_any_data_element_breaks_some_test`, `capability_check::webview_api_tests::removing_any_allowed_file_breaks_some_case`, `arch_check_cases_tests::removing_any_rule_element_breaks_some_case`는 규칙·목록 원소를 하나씩 빼고, 그래도 예제와 실제 저장소(`repository_outcome`, `repository_findings`, `check_webview_apis(src-tauri)`)가 모두 통과하는 원소가 있으면 실패한다. 이 검사가 보는 것은 제품 코드가 옳은지가 아니라 하네스 규칙이 최소한인지(빼면 무엇이 깨지는지)다. 그래서 다음처럼 나눈다.

| 성격 | 어디서 도는가 |
|---|---|
| 실제 저장소가 규칙을 어기는지(제품 코드의 위반) | 게이트에 남는다. 같은 데이터로 같은 저장소를 검사하는 게이트 단계 `just raw-types`(`check_members`), `just disable-check`(`check_repository`), `just capability-check`(`check_webview_apis`), `just arch-check`가 모든 병합에서 돈다. 각 테스트 앞머리의 "변이 전 통과" 단언도 이 단계들과 같은 것을 본다 |
| 규칙 원소 하나를 빼도 아무것도 깨지지 않는지(규칙의 최소성) | 규칙·하네스 파일(`@rust`, 각 `harness/<검사>/`)이 바뀐 병합에서만 게이트에서, 그 밖에는 밤 `just slow-tests`에서 돈다. `crates/`·`apps/desktop/src-tauri/`·`apps/desktop/src/` 같은 제품 경로는 일부러 조건에 넣지 않았다 |

한계: 제품 코드가 바뀌어 어떤 허용 원소가 더는 필요 없어지면(예: 허용 파일에서 마지막 웹뷰 API 호출을 지운 병합) 그 사실은 게이트에서 드러나지 않고 그날 밤 `slow-tests` 작업에서야 드러난다. 이 경우 제품 코드는 여전히 규칙을 지키므로 주문·보안 경로가 열리지는 않는다. 남는 것은 쓸모없어진 허용 원소이며, 밤 실패를 감시 자동화가 고쳐 원소를 지운다. 주인 방침("오래 걸리는 것은 정해진 시간에 돌리고 실패는 감시 자동화가 고친다", 2026-12-05)에 따라 이 지연을 받아들인다.

## 게이트에서 빼고 예약 실행으로 옮긴 테스트

시간은 merge/pr27-2 macOS 실측(테스트 하나의 시간)이다. 모든 Node 테스트는 표의 경로에 더해 테스트 파일과 경로 안 모듈이 따라가는 로컬 import 파일이 바뀌어도 게이트에서 돈다. 경로 묶음: `@eslint` = ESLint 설정·로컬 규칙·위반 예제·`apps/desktop/package.json`·`tsconfig*`·`pnpm-lock.yaml`, `@ds` = `src/shared/ds`·`src/shared/lib`·`harness/ds-*`, `@rust` = `crates/xtask/`·`Cargo.toml`·`Cargo.lock`·`.cargo/`·`.config/nextest.toml`·`rust-toolchain.toml`.

### Node

| 테스트 | 파일 | CI 시간 | 게이트에서 도는 경로 | 이유 |
|---|---|---|---|---|
| H47 cargo-mutants partitions cover the exact full set without overlap | harness/ci/tests/h47-nightly.test.mjs | 350초 | `.cargo/mutants.toml`, `nightly.yml`, `harness/ci/tools.*`, `harness/mutants/` | cargo-mutants 목록을 129번 만든다. 변이 설정·도구 버전·밤 작업 분할에만 달려 있다 |
| regenerating from the current Rust source reproduces the committed files | apps/desktop/tests/generated-files.test.mjs | 296초 | `harness/generated-files/` | 게이트의 `node harness/generated-files/check.mjs` 단계가 같은 재생성·비교를 늘 한다 |
| screen audit: every route and state fills the window at every size and theme | apps/desktop/tests/screen-window-fill.test.mjs | 222초 | `apps/desktop/src/`, `index.html`, `vite.config.mjs`, `package.json`, `pnpm-lock.yaml`, `harness/screen-audit/` | 화면 코드가 바뀐 병합에서는 게이트에서 돈다. Rust만 바뀐 병합에서는 뺀다 |
| DS04 semantic unions require complete, local, consumed static token mappings | ds-semantic-variants.test.mjs | 316초 | `@eslint`, `@ds` | ESLint 규칙 자기 검사 |
| DS10 public contracts reject bypasses with actual app types and cannot be disabled inline | ds-public.test.mjs | 153초 | `@eslint`, `@ds` | ESLint 규칙 자기 검사 |
| DS07 actual Storybook index and CSF mutations fail the registered checker | ds07-integration.test.mjs | 125초 | `@ds`, `.storybook/`, `apps/desktop/package.json`, 루트 `package.json`·`pnpm-workspace.yaml`, `pnpm-lock.yaml`, `design/fonts/` | 카탈로그 검사기 자기 검사 |
| DS19 actual type-aware app rejects templates helpers aliases and imported semantic mappings | ds19-bypass.test.mjs | 83초 | `@eslint`, `@ds` | ESLint 규칙 자기 검사 |
| DS02 review runtime witnesses typecheck with actual app options and fail the actual ESLint configuration | ds-runtime.test.mjs | 75초 | `@eslint`, `@ds` | ESLint 규칙 자기 검사 |
| removing any rules.json element outside paths breaks some bash case | harness/claude-hooks/tests/bash-guard.test.mjs | 67초 | `.claude/hooks/`, `harness/claude-hooks/` | 셸 훅 규칙 변이 자기 검사 |
| a deprecated boundaries rule only prints a console warning and passes --max-warnings 0 (S-19) | boundaries.test.mjs | 51초 | `@eslint` | ESLint 플러그인 동작 확인 |
| removing any key of the Vitest test options makes some case fail | vitest.test.mjs | 47초 | `vitest.config.mjs`, `harness/vitest-check/`, `package.json`, `pnpm-lock.yaml` | Vitest 설정 검사기 변이 자기 검사 |

### Rust (모두 `xtask::bin/xtask`)

| 테스트 | CI 시간 | 게이트에서 도는 경로 | 이유 |
|---|---|---|---|
| arch_check_cases_tests::removing_any_rule_element_breaks_some_case | 522초 | `@rust`, `harness/arch-check/` | 규칙 원소 변이 자기 검사 |
| disable_control::tests::removing_any_data_element_breaks_some_test | 218초 | `@rust`, `harness/disable-control/` | 정책 원소 변이 자기 검사 |
| raw_types::tests::removing_any_data_element_breaks_some_test | 169초 | `@rust`, `harness/raw-types/` | 목록 원소 변이 자기 검사 |
| network_sandbox_tests::cargo_run_does_not_use_the_sandbox | 123초 | `@rust`, `crates/toss-smoke/`, `harness/sandbox/` | toss-smoke를 처음부터 빌드한다 |
| lint_file::tests::examples_apply_and_fail_the_expected_checks | 110초 | `@rust`, `harness/lint-file/`, `justfile` | 예제마다 실제 검사 도구를 띄운다 |
| source_check::tests::repository_passes_source_checks | 96초 | `@rust`, `harness/source-checks/` | 게이트의 `just source-check`가 같은 저장소 검사를 한다 |
| arch_check_cases_tests::every_case_reports_exactly_its_findings | 90초 | `@rust`, `harness/arch-check/` | 사례 작업 공간마다 cargo metadata |
| test_diff::approval_tests::h49_historical_fixture_changes_match_exactly_two_prior_findings | 74초 | `@rust`, `harness/test-diff/` | 과거 이력 재현 |
| mutants_check::tests::cross_crate_tests_catch_application_mutants_and_disconnection_survives | 64초 | `@rust`, `harness/mutants/` | 실제 cargo-mutants 실행 |
| test_diff::h62_tests::h62_four_real_historical_cases_reproduce_exact_counts_and_pass_only_with_exact_bundle | 61초 | `@rust`, `harness/test-diff/` | 과거 병합 재현 |
| test_diff::h62_tests::h62_missing_finding_extra_finding_and_wrong_hash_reject_the_entire_bundle | 55초 | `@rust`, `harness/test-diff/` | 과거 병합 재현 |
| disable_control::tests::repository_passes_disable_check | 51초 | `@rust`, `harness/disable-control/` | 게이트의 `just disable-check`가 같은 저장소 검사를 한다 |
| mutants_check::h63_tests::h63_platform_shards_partition_live_catalog_and_write_receipts | 42초 | `@rust`, `harness/mutants/` | 실제 cargo-mutants 목록 |
| arch_check_cases_tests::real_workspace_passes_arch_check | 42초 | `@rust`, `harness/arch-check/` | 게이트의 `just arch-check`가 같은 실제 작업 공간 검사를 한다 |
| mutants_check::tests::domain_file_scope_ignores_application_in_the_configured_targets | 38초 | `@rust`, `harness/mutants/` | 실제 cargo-mutants 목록 |
| raw_types::tests::repository_passes_raw_types | 31초 | `@rust`, `harness/raw-types/` | 게이트의 `just raw-types`가 같은 저장소 검사를 한다 |
| capability_check::webview_api_tests::removing_any_allowed_file_breaks_some_case | 30초 | `@rust`, `harness/capability-check/` | 허용 파일 변이 자기 검사 |
| lint_file::tests::reports_name_the_checks_left_to_just_check | 20초 | `@rust`, `harness/lint-file/`, `justfile` | 실제 검사 도구로 보고를 만든다 |

게이트에 남긴 것: domain의 속성 테스트(4096 사례, 금액·수량 계산이라 등급 3), 화면 동작 테스트(채팅 패널 등), `linting src prints nothing`(제품 코드가 바뀔 때마다 의미가 있다), 커버리지.

## 테스트를 빠르게 한 것

| 테스트 | 느린 이유 | 고친 방법 | 로컬 전 → 후 |
|---|---|---|---|
| removing any single allowlist entry makes some case fail, adding a file to any allowlist makes some case fail (`local-allowlists.test.mjs`) | 변이마다 위반 사례 547개 전체를 타입 정보 린트로 다시 돌렸다 | 지운·더한 경로와 이름이 같은 사례를 먼저 린트하고, 거기서 실패가 없을 때만 전체를 린트한다. "살아남은 변이"는 전체 린트에서도 실패가 없을 때만 나오므로 판정은 같다 | 54.4초 → 4.7초, 11.1초 → 0.5초 |
| H47 cargo-mutants partitions (`h47-nightly.test.mjs`) | `cargo mutants --list`를 129번 차례로 돌렸다 | 같은 129번을 코어 수만큼 동시에 돌리고 결과는 분할 순서대로 검사한다 | 282초 → 27.6초(16코어) |
| DS04 semantic unions 외 DS 타입 테스트 16개 파일 | 사례마다 앱 전체 사본을 `tsc -p`로 처음부터 검사했다 | 같은 프로젝트를 `--incremental --tsBuildInfoFile <tsconfig>.<컴파일러>.tsbuildinfo`로 다시 검사한다. 바뀐 파일과 그 의존 파일만 다시 검사하고 진단은 같다. 도우미는 `apps/desktop/tests/paths.mjs`의 `incrementalBuild` | DS04 61초 → 21.7초, DS10 42초 → 18초, 나머지 15개 파일 166초 → 98초 |

## 전후 시간

로컬은 16코어 macOS(다른 작업과 함께 돌아 잡음이 있다), CI는 merge/pr27-2 macos-15(3코어) 실측과 그 로그의 테스트별 시간으로 낸 추정이다. "게이트(평소)"는 목록의 경로가 바뀌지 않은 병합이다.

| 단계 | 로컬 전 | 로컬 후(게이트 평소) | 로컬 후(목록 전부 실행) | CI 전(실측) | CI 후(추정, 테스트 합계 기준) |
|---|---|---|---|---|---|
| `apps/desktop/tests` | 183초 | 64초 | 160초 | 28분(테스트 합계 3227초) | 테스트 합계 약 1400초, 약 12분 |
| `harness/ci/tests` | 288초 | 34초 | - | 6분(합계 438초) | 합계 89초, 약 1분 |
| `harness/claude-hooks/tests` | 49초 | 16초 | - | 1.3분(합계 119초) | 합계 53초 |
| `cargo nextest run --workspace` | 412초 | 290초 | - | 23분(합계 4113초) | 합계 2276초, 가장 긴 테스트 140초 |

## 결과

- 제품 코드만 바뀐 병합에서 게이트는 위 목록을 돌지 않는다. 하네스 자료·검사 코드나 테스트가 import하는 도우미가 바뀐 병합에서는 그 하네스의 자기 검사가 게이트에서 돈다.
- 게이트에서 빠진 테스트가 실패하면 다음 날 밤 작업에서 안다. 그 사이 병합된 변경이 원인일 수 있다. 특히 제품 코드 변경이 규칙 원소를 쓸모없게 만든 것은 밤에야 드러난다(위 "실제 저장소를 증인으로 쓰는 최소성 검사").
- 목록에 테스트를 더하거나 빼는 것은 이 ADR을 고치는 결정이다(`slow-tests.json`은 보호 파일).
- 바뀌면 다시 볼 조건: 밤 작업이 게이트에서 빠진 테스트로 자주 실패할 때, 병렬 검사(PR #30)로 게이트가 충분히 짧아질 때.

## 남는 한계

- 제품 코드 변경이 규칙·허용 목록 원소를 쓸모없게 만든 것(최소성 위반)은 게이트에서 드러나지 않고 그날 밤 `slow-tests` 작업에서야 드러난다. 제품 코드의 규칙 위반은 게이트의 `just raw-types`·`just disable-check`·`just capability-check`·`just arch-check`가 계속 잡는다.
- 경로 조건의 자동 확장은 정적 `import`·`export … from`만 따라간다. 계산된 경로의 동적 `import()`, 파일 읽기, 경로 밖 자식 프로세스 스크립트에 대한 의존은 `triggers`에 손으로 적어야 하며, 빠뜨리면 그 의존만 바뀐 병합에서 해당 느린 테스트는 밤에야 돈다.

## 남은 것

- `coverage-check`(약 8분)는 손대지 않았다. domain 속성 테스트 4096 사례를 llvm-cov 아래에서 다시 돈다.
- Rust 의존성만 최적화해 빌드하는 프로필(`[profile.dev.package."*"]`)은 syn 기반 xtask 테스트를 크게 줄일 수 있으나 source-check가 매니페스트의 `profile` 표를 막는다(`manifest:table:profile`). 보안 정책 결정이라 이 ADR에서 하지 않는다.
- arch-check 파싱 캐시 한도(스레드당 2MB, 실제 작업 공간 17MB)를 올리는 실험은 113초 → 95초로 효과가 작아 넣지 않았다.
