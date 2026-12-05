# ADR 0208: master 보호 규칙을 위해 macOS 병합 검사를 merge-gate 워크플로로 옮기고 승인 기록 커밋도 merge/approve에서 검사한다

- 상태: 제안
- 날짜: 2026-12-05
- 결정한 사람: 사용자(2026-12-05 하네스 강화 ② 계획 승인 "이대로 진행")
- 관련 작업: 하네스 강화 ② master 보호 규칙(ruleset) 사전 작업
- 반영한 문서: `.github/workflows/ci.yml`, `.github/workflows/merge-gate.yml`, `harness/ci/approval-scope.mjs`, `harness/ci/remote-check.mjs`, `harness/ci/workflow-policy/check.mjs`, `harness/ci/workflow-policy/policy.json`, `harness/ci/tests/ruleset-merge-gate.test.mjs`, `docs/harness.md`, `docs/workflow.md` 2.8·2.9, ADR 0164

## 맥락

`master`에는 브랜치 보호도 ruleset도 없다. 쓰기 권한이 있으면 아무 커밋이나 푸시·강제 푸시·삭제할 수 있다. 병합은 `merge/<작업 ID>`에 `--no-ff` 병합 커밋 `M`을 올려 CI를 돌리고, 초록이면 `master`를 `M`으로 fast-forward한다. 승인 기록 커밋 `I`(`harness/test-diff/bundles/*.toml` 또는 `harness/test-diff/approvals.toml`만 바꾼 단일 부모 커밋)는 검사 없이 `master`에 직접 올렸다(ADR 0164, workflow 2.9).

GitHub ruleset의 필수 검사는 직접 푸시에도 적용된다. 푸시하려는 커밋이 필수 검사를 이미 통과했어야 받아 준다. 그래서 지금의 `merge/*` → fast-forward 방식을 그대로 두고 막을 수 있다. 켜기 전에 저장소 쪽 구멍 두 개를 막아야 한다.

1. 건너뛴 작업은 필수 검사에서 통과로 친다. `ci.yml`의 `macos-branch`는 PR에서 `if`로 건너뛰어 `skipped`가 된다. 이 작업을 필수로 걸면 macOS 전체 검사 없이 Linux만 통과한 PR 커밋을 `master`로 올릴 수 있다.
2. 필수 검사가 켜지면 검사하지 않은 `I`를 `master`에 올릴 수 없다.

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| macOS 전체 `just check`(옛 `ci.yml`의 `macos-branch`)를 `push: branches: [merge/**]`에서만 도는 새 워크플로 `.github/workflows/merge-gate.yml`의 작업 `merge-gate`로 옮긴다. PR 이벤트는 두지 않는다 | PR 커밋에는 `merge-gate` 검사가 아예 생기지 않으므로 필수 검사가 "대기"로 남아 막힌다. 같은 워크플로 안에서 `if`로 건너뛰면 `skipped`=통과가 된다 | `ci.yml`에 남기고 `if`로 거르기(건너뜀이 통과로 친다), PR 필수(GitHub 병합 버튼이 `M` 위에 새 커밋을 만들어 승인 묶음 구간이 깨진다) | 계획 2026-12-05 |
| `ci.yml`의 `master` 푸시 사후 검사(`macos`), 변경분 변이(`diff-mutants-*`), 알림(`notify`), 동시성, 시간 제한, 캐시 없음, 임시 폴더 감사·커버리지(`just check`·`coverage-check` 안)는 그대로 둔다 | 바꾸는 것은 PR에서 건너뛰던 작업 하나뿐이다 | | |
| `merge-gate.yml`은 `ci.yml`과 같은 형태의 동시성(`${{ github.workflow }}-${{ github.ref }}`, 진행 중 취소)을 둔다. 실패 알림은 두지 않는다 | 옛 `macos-branch`도 `merge/**`에서는 알림이 없었다(`notify`는 `master` 푸시만) | | |
| 승인 기록 커밋 `I`도 `merge/approve-<작업 ID>`에 먼저 푸시해 필수 검사를 거친 뒤 `master`를 fast-forward한다 | ruleset이 켜지면 검사하지 않은 커밋은 `master`에 못 들어간다 | ruleset 우회 허용(봇도 주인 계정으로 푸시하므로 우회를 두면 보호가 없어진다) | 계획 2026-12-05 |
| `ci.yml`의 `linux`와 `merge-gate.yml`의 `merge-gate`는 셋째 단계 `scope`(`node harness/ci/approval-scope.mjs`)가 `heavy=no`를 내면 무거운 단계를 건너뛰고 성공으로 끝난다. 판정 조건은 아래 "건너뛰기 판정"이다 | `I`의 검사를 몇 분 안에 끝낸다. 다른 파일이 하나라도 섞이면 전체 검사를 돈다 | 작업 `if`로 건너뛰기(작업이 `skipped`가 되어 판정과 무관하게 통과로 보인다), 승인 커밋만 필수 검사에서 빼기(ruleset은 경로로 예외를 둘 수 없다) | |
| `linux`의 빠른 경로에서도 `tools`와 `hook config and hashes`는 돈다 | 보호 파일 해시·Codex 허용 목록 검사는 몇 초이고, 기존 계약 테스트(`pr-hook-config.test.mjs`)가 이 단계를 조건 없는 단계로 고정한다 | 모두 건너뛰기 | |
| `remote-check`의 필수 워크플로에 `merge-gate.yml`(작업 `merge-gate`, 단계 `branch checkout`·`just check`)을 더하고, `ci.yml`의 비-`master` 실행에는 macOS 작업을 요구하지 않는다. `master` 실행은 지금처럼 `macos`를 요구한다 | 원격 증거의 범위는 그대로(Linux·macOS 전체·변이·서명)다. 빠른 경로 실행은 필수 단계가 `skipped`라서 원격 증거로 받지 않는다(`INVALID_EVIDENCE`) | | |
| 워크플로 정책(`check.mjs`)은 `merge-gate.yml`의 푸시 트리거를 `merge/**` 하나로 고정하고(`policy.mergeGatePushBranches`), `push` 밖의 이벤트를 `event:merge-gate-push-only`로 거부하며, 최상위 동시성을 요구한다. `ci.yml`은 `macos`와 `linux`가 있으면 동시성을 요구한다 | PR 이벤트가 다시 붙으면 1번 구멍이 되살아난다 | | |

### 바뀐 작업 구성

| 워크플로 | 작업 | 이벤트 | 전 | 후 |
|---|---|---|---|---|
| `ci.yml` | `linux` | `master`·`merge/**` 푸시, `master` 대상 PR | 모든 단계 | `scope` 뒤의 무거운 단계는 `heavy != 'no'`에서만 |
| `ci.yml` | `macos` | `master` 푸시 | 전체 `just check` | 그대로 |
| `ci.yml` | `macos-branch` | `merge/**` 푸시(PR에서는 `skipped`) | 전체 `just check` | 없앰 |
| `merge-gate.yml` | `merge-gate` | `merge/**` 푸시만 | (없음) | 옛 `macos-branch`의 단계 + `scope`, 무거운 단계는 `heavy != 'no'`에서만 |
| `ci.yml` | `diff-mutants-plan`·`-linux`·`-macos`·`-verdict` | 푸시 | 그대로 | 그대로 |
| `ci.yml` | `notify` | `master` 푸시 실패 | `linux`·`macos`·`diff-mutants-verdict` | 그대로 |
| `signatures.yml` | `signatures` | 모든 푸시, PR | 그대로 | 그대로 |

### 건너뛰기 판정

`harness/ci/approval-scope.mjs`의 `scopeFor`가 아래를 모두 만족할 때만 `heavy=no`를 낸다. 하나라도 어긋나거나 Git 확인이 실패하면 `heavy=yes`(전체 검사)다. `GITHUB_OUTPUT`에는 `heavy=no`일 때만 쓴다. 무거운 단계의 조건은 `steps.scope.outputs.heavy != 'no'`라서 출력이 없거나 `no`가 아닌 값이면 전체 검사를 돈다(닫힌 실패). 판정 스크립트가 출력 쓰기를 잃어도 빈 성공이 되지 않는다.

1. 이벤트가 `push`다(PR·예약·수동 실행은 전체 검사).
2. 참조가 `refs/heads/merge/approve-`로 시작한다.
3. `SHA`가 40자리이고 체크아웃한 `HEAD`와 같다.
4. 부모가 정확히 하나이고, 그 부모가 체크아웃 시점의 `refs/remotes/origin/master`다.
5. 부모와의 차이(`git diff-tree -r --no-renames`)가 비어 있지 않고, 모든 항목이 추가(`A`) 또는 수정(`M`)이며 새 모드가 일반 파일(`100644`)이고, 경로가 `harness/test-diff/approvals.toml` 또는 `harness/test-diff/bundles/<이름>.toml`(하위 폴더 없음)이다.

조건은 `harness/ci/tests/ruleset-merge-gate.test.mjs`가 가짜 저장소와 실제 Git 저장소 양쪽으로 고정한다.

### test-diff 승인 이력과의 관계

`test-diff`는 승인 기록을 `refs/remotes/origin/master`(`trusted_authority`)의 첫 부모 이력에서 읽는다. 새 순서에서도 `I`는 `M`의 브랜치 검사 전에 `origin/master`에 있다. `I`를 `merge/approve-<작업 ID>`에서 검사할 때는 빠른 경로라 `test-diff`가 돌지 않고, 전체 검사로 떨어져도 `I`에는 테스트 변경이 없어 승인 기록이 필요 없다. `master`를 `I`로 fast-forward한 뒤 `master` 푸시의 사후 검사는 지금과 같이 전체를 돈다. 따라서 승인 이력 판정은 바뀌지 않는다.

### 새 병합 순서(승인 기록이 있는 작업)

1. 메인이 `master` 위에 `I`를 만든다.
2. `git push origin HEAD:refs/heads/merge/approve-<작업 ID>`로 올리고 `linux`·`merge-gate`·`diff-mutants-verdict`·`signatures`가 초록인지 확인한다.
3. `git push origin <I의 SHA>:refs/heads/master`로 `master`를 `I`로 fast-forward하고 `git fetch origin master`로 추적 참조를 갱신한다.
4. `merge/<작업 ID>`에서 `M`을 만들어 푸시하고, `just remote-check <M의 SHA>` 통과 뒤 `master`를 `M`으로 fast-forward한다.

### ruleset `master-protect`(주인이 만든다)

| 규칙 | 값 |
|---|---|
| 대상 | `master`, 활성 |
| 삭제 금지 | 켬 |
| 강제 푸시 금지 | 켬 |
| 필수 검사 | `linux`, `merge-gate`, `diff-mutants-verdict`, `signatures` (GitHub Actions 앱) |
| PR 필수 | 끔 |
| 선형 이력 | 끔 |
| 우회 허용 | 없음 |

### 비상 절차

필수 검사가 CI 장애로 계속 실패하거나 GitHub 쪽 문제로 정상 병합이 막히면 주인이 직접 한다. 에이전트는 ruleset을 바꾸지 않는다.

1. 주인이 저장소 설정 → Rules → `master-protect`를 비활성으로 바꾼다(또는 `gh api -X PUT repos/<저장소>/rulesets/<ID> -f enforcement=disabled`).
2. 필요한 푸시를 한다. 강제 푸시는 비상 때도 하지 않는다.
3. 바로 다시 활성으로 바꾸고(`enforcement=active`), 검사 안 된 커밋 푸시가 거부되는지 한 번 확인한다.
4. 끈 이유·시간·올린 커밋을 작업 기록에 남긴다.

## 알려진 빈틈

- 워크플로와 `approval-scope.mjs`는 푸시된 커밋의 것이 돈다. 이 둘을 바꾸면서 판정을 거짓으로 만드는 커밋은 그 실행에서 빠른 경로를 흉내 낼 수 있다. 막는 것은 `just check`의 워크플로 정책(전체가 보호된 `policy.json`의 `expected`와 같아야 한다)과 보호 경로 서명 검사, 리뷰다(ADR 0020과 같은 한계).
- 필수 검사는 이름(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`)과 GitHub Actions 앱으로만 고정된다. `merge/**`가 아닌 브랜치(예: `feature/x`)에 `signatures.yml` 같은 워크플로 정의를 바꿔 `linux`·`merge-gate`·`diff-mutants-verdict` 이름의 빈 작업을 더한 커밋을 푸시하면, 그 브랜치에서는 `ci.yml`·`merge-gate.yml`이 돌지 않아 `just check`의 워크플로 정책도 돌지 않는다. 필수 검사 네 개가 모두 초록이 되어 ruleset은 이 커밋으로 `master`를 fast-forward하는 푸시를 받는다. 보호 경로 서명 검사는 `harness/ci/signatures/lock-point.txt`가 비어 있어 지금은 비활성이다. 지금 이를 막는 것은 로컬 편집 훅(`.github/` 보호 경로)과, 들어온 뒤의 `master` 푸시 사후 검사·알림뿐이다. 근본 대책은 하네스 강화 ③(보호 경로 서명, `lock-point.txt` 활성화)이다. 개인 저장소라 ruleset의 "필수 워크플로"(특정 워크플로 파일을 강제하는 규칙)는 쓸 수 없다. ruleset을 켠 뒤의 실측 시험에 워크플로 정의를 바꾼 커밋을 넣는다.
- `diff-mutants-verdict`는 PR에서 `skipped`라 PR 커밋에서 통과로 보인다. PR 커밋은 `merge-gate`가 없어서 막힌다. `merge-gate`를 필수 검사에서 빼면 이 구멍이 다시 열린다.
- `nightly.yml`의 `linux` 작업은 `if: github.event.schedule == '0 18 * * *'`라서, 아무 ref에서 `workflow_dispatch`로 실행하면 그 ref 머리 커밋에 `skipped` `linux` 검사가 생기고 건너뜀은 통과로 친다. 따라서 `merge/**`가 아닌 커밋을 실제로 막는 필수 검사는 `merge-gate` 하나다. 필수 검사 목록이나 `nightly.yml` 작업 이름을 고칠 때 이 점을 다시 본다.
- 빠른 경로는 승인 기록의 내용이 올바른지 보지 않는다. 내용은 `M`의 `test-diff`가 판정하고, 틀린 기록은 예외를 주지 않으므로 `M`이 실패한다.
- 건너뛴 작업을 통과로 치는 동작과 직접 푸시에 필수 검사가 적용되는 동작은 GitHub 문서 기준이다. ruleset을 켠 직후 주인이 실제 푸시로 확인한다.

## 결과

- PR 커밋, 검사하지 않은 커밋은 ruleset이 켜진 뒤 `master`에 들어가지 못한다. 정상 경로는 `merge/<작업 ID>`의 `M`과 `merge/approve-<작업 ID>`의 `I` 두 가지다.
- 릴리스 버전 커밋도 `merge/**`를 거쳐야 한다. 태그 보호는 이번 범위가 아니다.
- 바뀌면 다시 볼 조건: GitHub가 건너뛴 작업을 필수 검사에서 실패로 치게 바뀌거나, ruleset이 경로 예외를 지원하게 될 때. 승인 기록 경로가 `harness/test-diff/` 밖으로 옮겨질 때.
