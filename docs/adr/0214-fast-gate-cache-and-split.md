# ADR 0214: 필수 검사 linux·merge-gate를 빌드 캐시와 나눈 작업으로 줄이고 두 이름은 닫힌 집계로 둔다

- 상태: 제안
- 날짜: 2026-12-06
- 결정한 사람: 사용자(주인 목표 "병합 대기 5분 안팎"), 조정자 답변(2026-12-06: 플랫폼 중립 검사는 ubuntu로 옮기고, ci의 linux가 같은 커밋에서 이미 도는 검사는 merge-gate에서 빼도 된다. linux도 `linux-*`로 나누고 PR 이벤트에서 같은 구성을 돈다)
- 관련 작업: CI 단축(`ci/fast-gate`), ADR 0208(필수 검사 이름), ADR 0209(느린 테스트 예약 실행), ADR 0210(merge-gate 두 작업 분할)
- 대체하는 서술: ADR 0210의 `merge-gate-ts`·`merge-gate-rust` 분할과 `merge-gate-split.test.mjs`, ADR 0020 "캐시" 절의 "캐시를 쓰지 않는다", ADR 0133의 "CI에 컴파일 캐시 복원 액션을 넣는 예제를 거부한다"
- 반영한 문서: `justfile`, `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `harness/ci/split-jobs.mjs`, `harness/ci/macos-app-tests.json`, `harness/ci/build-cache.mjs`, `harness/ci/merge-gate-verdict.mjs`, `harness/ci/remote-check.mjs`, `harness/ci/slow-tests.mjs`, `harness/ci/linux/exclusions.mjs`, `harness/ci/linux/offline.mjs`, `harness/ci/workflow-policy/check.mjs`·`policy.json`·`cases.json`·`examples/cache-*.workflow`, `harness/check-list/justfile.json`, `harness/ci/tests/fast-gate-split.test.mjs`, `docs/harness.md` 1.1·1.2, `docs/workflow.md` 2.8·2.9

## 맥락

`master` ruleset의 필수 검사는 `linux`, `merge-gate`, `diff-mutants-verdict`, `signatures` 넷이고, 병합 대기는 그중 가장 긴 것이다. PR #33 병합 실행(2026-12-05)의 단계별 시간은 아래와 같다.

| 필수 검사 | 시간 | 가장 큰 몫 |
|---|---|---|
| `merge-gate` (`merge-gate-rust`) | 46.6분 | nextest 빌드 7.3분·실행 13.3분, 커버리지 9.4분, arch-check 3.7분, generated-files 2.9분, clippy 3.1분, cargo-mutants 설치 1.7분 |
| `merge-gate` (`merge-gate-ts`) | 19.6분 | 앱 Node 테스트 11.8분, 설치·정적 검사 |
| `linux` | 34분 | 테스트 15.7분(빌드 4.4분·실행 11.3분), 커버리지 8.9분, Linux 검사 4.6분, 시각 회귀 3.7분 |
| `diff-mutants-verdict` | 약 4.5분 | 계획 4.2분(변이 조각이 없을 때) |
| `signatures` | 0.4분 | |

시간의 대부분은 매번 처음부터 하는 컴파일(작업 공간 전체 테스트 빌드 5~7분, clippy 3분, 커버리지 계측 빌드 2분)과 한 러너에서 줄지어 도는 테스트다. 저장소는 공개라 표준 러너 사용량 한도가 없지만, macOS 러너는 계정당 동시 5개다.

실험(`exp/fast-gate-cache`, 2026-12-06)에서 확인한 것:

| 실험 | 결과 |
|---|---|
| macOS 테스트 빌드, 캐시 없음 | 7.1분, `target` 8.4GB, 캐시 2.06GB |
| macOS, 디버그 정보 끔(`CARGO_PROFILE_DEV_DEBUG=false`) | 5.7분, `target` 3.8GB, 캐시 1.09GB |
| macOS, 캐시 복원 뒤 | 복원 40초, 빌드 20초(`src-tauri`만 다시), clippy 4초 |
| Linux 테스트 빌드, 캐시 없음 → 디버그 정보 끔 | 3.6분·`target` 22GB → 2.2분·2.3GB |
| Linux, 캐시 복원 뒤 | 빌드 0.2초 |
| 복원만 하고 파일 시각을 그대로 둔 경우 | checkout이 모든 파일 시각을 새로 써서 작업 공간 crate를 전부 다시 빌드한다 |

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `merge-gate.yml`을 `merge-gate-static`·`merge-gate-app-linux-1..4`(ubuntu), `merge-gate-macos-rust`·`merge-gate-app-1..2`·`merge-gate-hooks`(macOS)로 나누고 `merge-gate`는 아홉 작업을 `needs`로 받는 닫힌 집계로 둔다 | 플랫폼 중립 검사는 ubuntu에서 같은 결과를 낸다. 앱 Node 테스트(11.8분)가 macOS 몫의 병목이었다. 브라우저·WKWebView를 쓰는 화면 감사 테스트와 macOS 파일 시스템·빌드를 전제하는 테스트(목록 `harness/ci/macos-app-tests.json`)만 macOS 2조각에서, 나머지는 ubuntu 4조각에서 돈다 | 두 작업 유지(ADR 0210, 46분), 앱 테스트를 모두 macOS 3조각(측정 조각당 5.5분, macOS 동시 한도를 다 쓴다) |
| `ci.yml`의 `linux`를 `linux-static`, `linux-visual`, `linux-test-1..6`, `linux-coverage`로 나누고 `linux`는 아홉 작업을 받는 닫힌 집계로 둔다. PR 이벤트에서도 같은 구성이 돈다 | 테스트(15.7분)를 `--partition count:k/6`으로, 커버리지·시각 회귀를 따로 돌린다 | 이름 바꾸기(ruleset을 바꿔야 한다) |
| 두 집계 작업은 `harness/ci/merge-gate-verdict.mjs verdict <파일> <작업>`이 `toJSON(needs)`를 읽어, 받은 결과의 작업 이름이 체크아웃한 워크플로 파일에 적힌 그 집계 작업의 `needs`(`expectedParts`)와 같고 모든 작업이 `success`이며 `checked=yes`를 냈고 `heavy` 판정이 모두 같을 때만 통과한다 | `always()` 없이는 앞 작업 실패 때 집계가 `skipped`가 되어 통과로 친다. 판정 스크립트는 `split-jobs.mjs`를 읽지 않는다. 워크플로 파일의 `needs`가 `split-jobs.mjs` 목록과 같음은 워크플로 정책(`expected`와 `needs:<이름>-verdict`)과 계약 테스트가 고정하고, 원격 판정(`remote-check`)은 `split-jobs.mjs` 목록으로 작업을 요구한다 | 작업마다 필수 검사 등록 |
| 워크플로 정책은 `merge-gate.yml`의 `merge-gate`와 `ci.yml`의 `linux`에만 `always()`를 허용하고, `needs`가 각각 다른 모든 작업·`linux-`로 시작하는 모든 작업과 같아야 한다(`needs:<이름>-verdict`) | 작업을 더하고 집계에서 빼는 길을 막는다 | |
| 빌드 캐시(`actions/cache/restore`·`save` v6.1.0, SHA 고정)는 `target`, `apps/desktop/src-tauri/gen`, cargo 레지스트리 색인·`.crate`, git db, `cargo-mutants` 실행 파일만 담는다. 키는 `<종류>-hashFiles(Cargo.lock, rust-toolchain.toml, harness/ci/tools.json)-<SHA>`이고 앞부분으로 가장 가까운 것을 받는다 | 판정 입력(소스, 테스트 목록, 승인 기록)은 담지 않는다. `test-diff`·temp-audit·`coverage-check`의 `llvm-cov clean --workspace`는 매번 새로 돈다 | `Swatinem/rust-cache`(정책 밖 액션, 출처 확인 없음), sccache(ADR 0133) |
| 저장은 `ci.yml`의 `master` 푸시에서만 한다(`github.event_name == 'push' && github.ref == 'refs/heads/master'`, 정책 `cache:<작업>`). `linux-static`·`linux-test-1`·`linux-coverage`·`macos`가 각각 `linux-static`·`linux-test`·`linux-coverage`·`macos` 종류를 저장한다 | 저장 단계가 있는 워크플로가 도는 곳을 `master`에 들어간 코드로 한정한다. 다만 이것만으로 신뢰 경계가 닫히지는 않는다. 캐시 쓰기 권한은 워크플로 정의가 아니라 실행 토큰에 붙으므로, 같은 ref에서 먼저 돈 커밋(예: 같은 `merge/**` 브랜치나 PR의 앞 푸시, 검사를 통과하지 못한 커밋)이 자기 단계 안에서 캐시 API로 그 ref 범위에 항목을 심을 수 있다. 다음 실행은 자기 ref 범위를 `master`보다 먼저 찾으므로 그 항목을 받고, `tar -P`는 절대 경로를 풀어 복원 뒤 단계의 스크립트를 바꿀 수 있다. 앞 커밋이 실행 중 빼낸 토큰으로 다음 실행의 복원 전 확인 직후에 항목을 심는 경쟁도 있다. 그래서 아래 세 가지로 막는다. 첫째, 복원을 하나의 커밋만 쓰는 ref로 한정한다(ref 이름에 SHA를 묶음). 둘째, 복원 전 확인이 그 ref 범위가 비었는지 본다. 셋째, 복원 뒤 확인이 받은 키의 형식과 출처를 본다 | PR·`merge/**`에서 저장(브랜치 범위 캐시를 다른 실행이 받을 수 있다) |
| 복원 앞에 `build cache guard` 단계(`node harness/ci/build-cache.mjs guard`, id `cache-guard`, 환경은 `GH_TOKEN`만 덧붙인다)가 새로 체크아웃한 스크립트로 판정해 `allowed=yes`일 때만 복원한다. (1) 현재 ref가 `refs/heads/master`이거나, 이름이 `-<GITHUB_SHA 앞 12자>`로 끝나는 `refs/heads/merge/**`(예: `merge/train-1-0123456789ab`)여야 한다. PR 이벤트(`refs/pull/N/merge`), 형식이 맞지 않는 `merge/**`, 그 밖의 ref는 로그에 "빌드 캐시를 복원하지 않고 캐시 없이 돈다"를 남기고 캐시 없이 돈다. (2) master가 아니면 Actions 캐시 API를 `ref=<현재 ref>`로 모든 쪽까지 조회해, 그 범위에 항목이 하나라도 있거나 목록을 못 읽으면 막는다. 복원 단계와 그 뒤 확인 단계는 같은 조건(`<무거운 단계 조건> && steps.cache-guard.outputs.allowed == 'yes'`)으로만 돈다. 정책은 확인 단계의 명령·위치·환경을, 계약 테스트는 허용 ref 판정을 고정한다 | 실행 토큰은 그 실행의 ref 범위에만 캐시를 쓸 수 있다. ref 이름이 커밋 SHA에 묶이면 그 범위에서 도는 실행은 그 커밋의 실행(같은 SHA의 재실행 포함)뿐이므로, 다른 커밋이 그 범위에 항목을 심을 길이 없다. 이것이 확인과 복원 사이의 경쟁을 구조로 닫는다. (2)의 조회는 이중 방어다. 복원 뒤 확인은 이미 풀린 파일이 확인 스크립트 자신을 바꿀 수 있어 그것만으로는 닫히지 않는다. `master`로 올라가는 커밋에서 필수 검사가 보는 것은 `merge/**` 푸시 실행이므로, PR 실행이 캐시 없이 도는 것은 받아들인다 | 복원 뒤 확인만 두기, 복원 전 조회만 두기(조회와 복원 사이 경쟁이 남는다), PR 실행에서도 복원 |
| 복원 바로 뒤에 `node harness/ci/build-cache.mjs restore`가 받은 키(`steps.<복원 id>.outputs.cache-matched-key`)를 본다. 키가 비지 않았는데 `<종류>-<64자리 해시>-<40자리 SHA>` 형식(종류는 `linux-static`·`linux-test`·`linux-coverage`·`macos`)이 아니면 그것만으로 복원한 경로를 모두 지운다. 형식이 맞으면 캐시 API로 그 키의 모든 항목을 모든 쪽까지 조회해, 하나라도 `ref`가 `refs/heads/master`가 아니거나 목록을 못 읽으면 지운다. 지우면 캐시 없이 진행한다. 정책(`cache:<작업>`)은 복원 바로 앞이 확인 단계이고, 복원과 그 다음 단계(이 명령)의 `if`가 그 확인 출력을 건 같은 조건이며, `CACHE_KEY`가 복원 단계 id의 `cache-matched-key`이고, 복원 앞에 `just`·`cargo` 단계가 없을 것을 요구한다 | ADR 0020이 캐시를 버린 이유(cargo는 `registry/cache`의 `.crate` 체크섬을 다시 보지 않는다, 브랜치 범위 캐시 바꿔치기)를 출처 확인으로 닫는다. 같은 키를 다른 브랜치가 먼저 저장해도 그 항목은 거부되고, 형식이 틀린 키는 출처 확인을 건너뛰는 길이 되지 못한다. 이 확인은 이미 풀린 파일 위에서 돌므로 경쟁을 닫는 장치가 아니다. 경쟁은 위의 ref 이름 묶음이 닫는다 | 복원만 하고 믿기, 키가 SHA로 끝날 때만 확인 |
| 같은 스크립트가 추적 파일과 그 상위 폴더의 시각을 2001-01-01로 맞추고, 캐시 커밋(키의 SHA)과 현재 커밋 사이에 바뀐 파일·추적되지 않는 파일과 그 상위 폴더는 현재 시각으로 둔다. 저장 전 `build-cache.mjs prune`이 `incremental`·`tmp`·`coverage`와 `.profraw`·`.profdata`를 지운다 | cargo는 시각으로 다시 빌드를 정한다. 바뀐 파일만 새 시각이라 바뀐 crate만 다시 빌드한다 | 내용 해시 기반 다시 빌드(cargo가 지원하지 않음) |
| CI(`GITHUB_ACTIONS=true`)에서는 `CARGO_PROFILE_DEV_DEBUG=false`, `CARGO_PROFILE_DEV_INCREMENTAL=false`로 빌드한다(justfile 전역 export). 로컬은 그대로다. 네트워크 차단 실행(`harness/ci/linux/offline.mjs`)은 환경을 `HOME`·`PATH`만 남기므로 `GITHUB_ACTIONS`도 넘긴다 | 캐시 크기가 절반, 빌드가 20~40% 준다. 변이 검사가 이미 같은 설정을 쓴다 | |
| nextest는 Linux 조각이 기존 제외 목록을 뺀 플랫폼 중립 crate를(`linux-test`와 같은 필터), `merge-gate-macos-rust`가 `slow-tests.mjs ... nextest --macos-only`(제외 목록에 든 crate와 그 테스트, `exclusions.mjs macos-only`)를 돈다 | 두 필터는 서로 여집합이라 테스트가 빠지거나 두 번 돌지 않는다. 플랫폼 중립 테스트를 macOS에서 다시 돌리지 않는다(조정자 답변) | macOS에서 전체 nextest 조각 실행(macOS 동시 5개 한도를 넘는다) |
| macOS 작업은 merge-gate 네 개, ubuntu 작업은 다섯 개다(계약 테스트가 macOS 4 이하를 고정). 같은 `merge/**` 푸시의 `diff-mutants-macos`(macOS 전용 crate가 바뀔 때만, 상한 2)는 남은 한 자리를 쓰고 둘째 조각만 대기한다 | 계정의 macOS 동시 5개 한도 | 훅 테스트를 ubuntu로(temp-audit·샌드박스 검사가 macOS 전제) |
| `check`·`check-audited`·`check-ts`·`check-rust-body`는 바꾸지 않는다. 나눈 작업은 새 레시피 `gate-static`·`gate-macos-rust`·`gate-app <k/N>`·`gate-app-linux <k/N>`·`gate-hooks`·`linux-test-part <k/N>`와 기존 `linux-check`·`hook-config-check`·`coverage-check`·`visual-check`를 돈다. merge-gate의 아홉 작업은 모두 `check-gate <부분>`으로 temp-audit 아래에서 돈다(ubuntu는 `os.tmpdir()` 아래 임시 폴더를 감사한다) | 로컬 `just check`와 `master`의 macOS 전체 검사는 그대로다 | `check` 자체를 나눠 다시 쓰기 |
| 계약 테스트 `harness/ci/tests/fast-gate-split.test.mjs`가 `check-ts`·`check-rust-body`의 모든 줄이 아래 표의 한 곳에서만 돌고(nextest와 앱 Node 테스트는 서로 여집합인 Linux·macOS 두 곳, `arch-check`와 `sqlcipher`는 플랫폼에 따라 결과가 달라 `linux-static`과 `merge-gate-macos-rust` 두 곳), 나눈 레시피에 `check`에 없는 줄이 없음을 고정한다 | 표와 레시피가 어긋나면 테스트가 실패한다 | |

### 검사 배치

`check-ts`와 `check-rust-body`의 각 줄이 어디서 도는지다. 준비 단계(`pnpm install`, `vite build`)는 필요한 작업마다 다시 한다.

| 검사 | 도는 곳 | 러너 |
|---|---|---|
| `ts-deps`, `ds-catalog`, `visual/check`, `ds-style`, `ds-tokens`, `gen-tokens --check`, `contrast`, prettier, `source-tree`, `config-files`, `tsc`, `ds-overflow/typecheck`, eslint 셋, `eslint-violations`, knip, `vitest-check`, `antigravity-hooks/config`, `gen-schema --check`, `disable-report`, `disable-report-since`, `hooks-installed` | `merge-gate-static` (`just check-gate static`) | ubuntu-24.04-arm |
| clippy(작업 공간 전체), `arch-check`(작업 공간 전체 의존 그래프, macOS 전용 crate 포함), `sqlcipher`(산출물 OpenSSL 미링크 확인은 darwin에서만 돈다), `generated-files`, nextest(macOS 전용 crate), `test-diff`(작업 공간 전체 `nextest list`가 macOS 전용 crate를 빌드한다) | `merge-gate-macos-rust` (`just check-gate macos-rust`) | macos-15 |
| 앱 Node 테스트 중 `harness/ci/macos-app-tests.json`의 11개(화면 감사, `generated-files`, `check-list`) (2조각) | `merge-gate-app-1..2` (`just check-gate app k/2`, `slow-tests.mjs ... --macos-only`) | macos-15 |
| 나머지 앱 Node 테스트 122개 (4조각) | `merge-gate-app-linux-1..4` (`just check-gate app-linux k/4`, `slow-tests.mjs ... --platform-neutral`) | ubuntu-24.04-arm |
| `tsc-violations`(대소문자 구분 예제가 macOS 파일 시스템을 전제한다), claude·codex·antigravity 훅 테스트, `harness/ci/tests` | `merge-gate-hooks` (`just check-gate hooks`) | macos-15 |
| `cargo fmt`, `deny`, `arch-check`(제외 목록을 뺀 범위), `source-check`, `sql-check`, `sqlcipher`(의존성 그래프만), `migration-check`, `capability-check`, `raw-types`, `disable-check`, `workflow-policy`, `review-records`, `exclusions verify` | `linux-static` (`just linux-check`) | ubuntu-24.04-arm |
| `codex-hooks/config`, `claude-hooks/hashes` | `linux-static` (`just hook-config-check`) | ubuntu-24.04-arm |
| nextest(플랫폼 중립 crate, 6조각) | `linux-test-1..6` (`just linux-test-part k/6`) | ubuntu-24.04-arm |
| `coverage-check`(정책 crate가 모두 플랫폼 중립) | `linux-coverage` | ubuntu-24.04-arm |
| 시각 회귀 | `linux-visual` | ubuntu-24.04-arm |

`linux-check`의 clippy(제외 목록을 뺀 작업 공간)는 `merge-gate-macos-rust`의 전체 clippy에 포함되므로 표에서 따로 세지 않는다.

## 결과

측정은 아래 "측정" 절에 적는다.

- 캐시가 맞으면 컴파일이 수십 초로 줄고, 각 작업은 준비(약 1~1.5분)와 자기 몫만 돈다.
- 러너 시간의 합은 준비가 작업 수만큼 반복되어 늘어난다. 공개 저장소라 비용은 없다.
- temp-audit(임시 폴더 감사)는 merge-gate의 모든 작업(`check-gate <부분>`)에 걸린다. ubuntu 작업은 `os.tmpdir()` 아래 임시 폴더를 감사한다. `ci.yml`의 `linux-*` 작업은 이 변경 전 `linux` 작업처럼 감사 없이 돈다. 로컬 `just check`와 `master`의 macOS 전체 검사는 여전히 모든 검사를 감사 아래에서 돈다.
- 병합 전에 macOS에서 보던 일부 검사가 병합 전에는 ubuntu에서만 돌고 macOS에서는 병합 뒤(`master` 푸시의 `macos` 전체 `just check`)에야 돈다. 플랫폼 중립 crate의 nextest, `macos-app-tests.json` 밖의 앱 Node 테스트, `merge-gate-static`의 TS·설정 정적 검사다. 이 검사가 macOS에서만 실패하면(파일 시스템 대소문자, 경로, 도구 동작 차이) 병합 전에는 드러나지 않고 `master`의 `macos` 작업이 실패해야 보인다. 실측에서 그런 차이가 난 검사(`tsc-violations`, `generated-files`, `check-list`, 화면 감사, `test-diff`, `arch-check`, `sqlcipher`)는 macOS 작업에 두었다.
- PR 이벤트 실행과 이름이 커밋 SHA로 끝나지 않는 `merge/**` 실행은 캐시 없이 돌아 캐시 없음 시간만큼 걸린다. 병합 브랜치 이름 규칙은 `merge/<작업 ID>-<병합 커밋 SHA 앞 12자>`다(workflow 2.8). 승인 기록 전용 `merge/approve-<작업 ID>`는 무거운 단계를 건너뛰어 캐시를 쓰지 않으므로 이름을 그대로 둔다.
- 열린 결정(주인): `master`의 `macos` 작업이 실패했을 때 다음 병합을 막을지 정하지 않았다. 지금은 막지 않는다. 막으려면 ruleset이나 병합 게이트가 직전 `master` 커밋의 `macos` 결과를 요구해야 한다.
- 캐시가 없거나 출처 확인에 실패하면 처음부터 빌드한다. 판정은 같고 시간만 길어진다.
- 캐시는 이전 캐시에 새 산출물을 더해 저장하므로, 빌드 설정(프로필·기능)이 바뀌면 쓰지 않는 산출물이 남아 커진다(측정 중 디버그 정보를 끄자 Linux 테스트 캐시가 4.5GB가 됐다). `Cargo.lock`·`rust-toolchain.toml`·`harness/ci/tools.json`이 바뀌면 키 앞부분이 달라져 처음부터 다시 만든다.
- `crates/mcp-bridge/tests/bridge_socket.rs`의 `bridge_fails_closed_when_server_rejects_and_closes_without_output`가 Linux 조각에서 한 번 `StreamIoFailed`로 실패하고 다시 돌리자 통과했다. 서버가 읽지 않은 데이터를 두고 닫을 때 Linux가 연결 재설정을 보내는 경쟁이며 이 변경 전부터 있던 불안정이다.
- 기존 테스트 변경: `ci-environment`, `ci-plumbing`, `clean-workflows`, `h52-ci-contract`, `h52-merge-gate`, `h52-remote-check`, `h52-review2`, `h52-review3`, `h63-diff-mutants`, `pr-hook-config`, `ruleset-merge-gate`, `workflow-policy`(작업 이름·집계·캐시 단계에 맞춤), `apps/desktop/tests/ds15-capture`(시각 회귀를 `linux-visual`에서 찾는다), `merge-gate-split.test.mjs` 삭제(`fast-gate-split.test.mjs`가 대체). Rust 기존 테스트는 바꾸지 않았다.

## 측정

측정은 `merge/fast-gate-measure` 브랜치에서 했다. 그 브랜치에만 캐시 저장 조건과 신뢰 ref를 그 브랜치로 바꾼 측정 전용 커밋을 두었고(병합하지 않는다), macOS 캐시는 `ci.yml`의 `macos` 대신 `merge-gate-macos-rust`가 저장하게 했다. 측정 전용 커밋 때문에 `merge-gate-hooks`의 하네스 CI 테스트 몇 개(저장 조건을 `master`로 고정한 계약, 2차는 5개)는 그 브랜치에서 실패한다. 시간은 작업 시작부터 집계 작업 끝까지다. 2차 측정은 독립 리뷰 수정(복원 전 확인, `merge-gate-macos-rust`의 `arch-check`·`sqlcipher`, ubuntu 작업의 temp-audit) 뒤 `merge/fast-gate-measure-2`에서 같은 방법으로 했다.

| 필수 검사 | 이전(PR #33) | 캐시 없음 | 캐시 있음 | 2차 캐시 없음 | 2차 캐시 있음 |
|---|---|---|---|---|---|
| `merge-gate` | 46.6분 | 11.8분(앱 macOS 3조각 구성, 측정 4회차) | 6.4분 | 23.9분(`merge-gate-macos-rust`가 러너 대기 3분 뒤 20.6분, 아래) | 7.3분(`merge-gate-hooks` 7.0분) |
| `linux` | 34분 | 7.8분 | 5.9분 | 10.7분 | 6.1분 |
| `diff-mutants-verdict` | 약 4.5분 | 4.9분 | 4.6분 | 6.6분 | 4.7분 |
| `signatures` | 0.4분 | 0.4분 | 0.4분 | 0.3분 | 0.3분 |

2차 캐시 없음에서 `merge-gate-macos-rust`는 본 단계가 17.3분이었다(clippy 3.4분, 새로 넣은 `arch-check` 3.6분·`sqlcipher` 0.4분, `generated-files` 1.7분, nextest 6.9분, `test-diff` 0.6분). 캐시가 있으면 본 단계는 168초로 `arch-check`·`sqlcipher`를 넣기 전(167초)과 같다. 2차 캐시 있음에서 가장 늦은 `merge-gate-hooks`(7.0분)는 바뀐 하네스 경로에 걸린 느린 하네스 테스트를 포함한 본 단계 303초이고, 측정 브랜치에서는 위 실패 때문에 집계가 실패했다. 복원 전 확인 단계는 측정 브랜치에서는 신뢰 ref라 API를 부르지 않아 1초 미만이었다. API를 부르는 PR 실행(`refs/pull/36/merge`, 항목 0개)에서는 작업마다 0~3초였고, 캐시 있는 실행에서도 같은 한 번의 조회라 시간은 같다. 3차 측정은 ref 이름을 커밋 SHA에 묶은 뒤 `merge/fast-gate-measure-3-<SHA 앞 12자>`에서 했다. 측정 전용 커밋은 저장 조건과 출처 확인을 그 이름 접두어로 바꾸고, 같은 SHA 재실행이 첫 실행이 저장한 캐시를 받도록 ref 범위 조회만 건너뛰었다. 이름 판정은 그대로라 모든 작업의 복원 전 확인이 SHA 이름으로 복원을 허용했다(1초). 같은 SHA를 다시 돌린 캐시 있는 실행은 `merge-gate` 6.3분(`merge-gate-macos-rust` 본 단계 166초), `linux` 6.1분으로 2차와 같았다. 캐시 없는 첫 실행은 `merge-gate` 16.4분, `linux` 11.1분이었다.

앱 테스트 배치는 실측으로 정했다. 실험 브랜치에서 133개 파일을 Linux(ubuntu-24.04-arm)에서 하나씩 돌렸다. `harness/screen-audit`를 쓰는 9개는 브라우저 대기로 25분 넘게 끝나지 않았고, `generated-files`(`gen-bindings`가 `src-tauri`를 빌드하다 `gobject-sys`에서 실패)와 `check-list`(대소문자 구분 파일 시스템에서 tsc 예제 결과가 다르다)가 실패했다. 나머지 122개는 통과했고 파일별 순차 시간의 합은 688초였다. 계약 테스트는 `harness/screen-audit/`를 가져오는 테스트가 모두 macOS 목록에 있음을 고정한다.

캐시가 있을 때(측정 8회차, 문서만 바뀐 커밋) 작업별 시간이다. 준비는 checkout부터 캐시 복원, 도구, 기준 커밋 받기까지다.

| 작업 | 러너 | 시간 | 본 단계 |
|---|---|---|---|
| `merge-gate-static` | ubuntu | 3.1분 | `gate-static` 150초 |
| `merge-gate-macos-rust` | macOS | 5.3분(캐시 저장 38초는 측정 브랜치에만 있다) | `check-gate macos-rust` 167초 |
| `merge-gate-app-1` / `-2` | macOS | 5.8분 / 3.3분 | 234초 / 97초(화면 감사 한 테스트가 175초) |
| `merge-gate-app-linux-1..4` | ubuntu | 2.0~3.3분 | 66~158초 |
| `merge-gate-hooks` | macOS | 6.2분 | 270초(바뀐 하네스 경로에 걸린 느린 하네스 테스트 포함) |
| `linux-static` | ubuntu | 2.7분 | `linux check` 122초 |
| `linux-visual` | ubuntu | 4.0분 | 시각 회귀 222초 |
| `linux-test-1..6` | ubuntu | 1.6~4.6분 | 54~234초(캐시 복원 10초) |
| `linux-coverage` | ubuntu | 5.7분 | 커버리지 292초 |

남은 병목은 셋이다. 커버리지(가장 느린 속성 테스트 하나가 계측 아래 약 3분), 화면 감사 테스트 하나(175초), 하네스 경로가 바뀐 병합에서 `merge-gate-hooks`의 하네스 CI 테스트(196초)다. 줄이려면 커버리지를 조각으로 나눠 프로파일을 합치는 xtask 변경, 화면 감사 테스트를 크기·테마별로 나누는 테스트 변경, 하네스 CI 테스트를 Linux로 옮기는 실측이 필요하다. Rust를 바꾼 병합에서는 변경분 변이(`diff-mutants-verdict`)가 이 표와 따로 가장 길 수 있다.

