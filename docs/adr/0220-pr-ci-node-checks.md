# ADR 0220: master 대상 PR에서 merge-gate의 ubuntu 작업과 같은 just 레시피를 PR 전용 작업으로 돈다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시(항목 88), 조정자 답변(2026-12-07: PR CI에는 ubuntu의 `gate-static`과 `gate-app-linux 1..4`만 넣고 `gate-hooks`는 병합 검사에만 둔다)
- 관련 작업: `gihwan-dev/ci-node-tests`, ADR 0208(필수 검사 이름), ADR 0214(나눈 작업과 닫힌 집계)
- 반영한 문서: `.github/workflows/ci.yml`, `harness/ci/workflow-policy/policy.json`(`expected`·`jobConditions`), `harness/ci/workflow-policy/check.mjs`, `harness/ci/split-jobs.mjs`(`PR_PARTS`), `harness/ci/tests/pr-node-checks.test.mjs`, `docs/harness.md` 1.1·1.2, `docs/workflow.md` 2.8, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

2026-12-07 통합 병합에서 `apps/desktop/tests/known-gaps.test.mjs` 실패가 `merge/**` 푸시의 `merge-gate.yml`에서야 드러났다. `master` 대상 PR의 `ci.yml`은 `linux-*`(Rust 정적 검사·nextest·커버리지·시각 회귀)만 돌고 Node 테스트를 하나도 돌지 않는다. 앱 Node 테스트, TS·설정 정적 검사, 훅·하네스 CI 테스트는 `merge-gate.yml`에만 있다. 그래서 PR이 초록이어도 병합 브랜치에서 실패하고, 고친 뒤 병합 검사를 다시 돌려야 한다.

PR 이벤트 실행은 빌드 캐시를 복원하지 않는다(ADR 0214). PR CI의 가장 긴 작업은 캐시 없는 `linux-test-*`이고, 최근 PR 실행 여덟 번의 전체 시간은 7.8~8.8분이었다(예: 실행 47694147164, `linux-test-3` 451초, `linux-coverage` 437초).

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `ci.yml`에 `pr-static`, `pr-app-linux-1..4`를 더한다. 각 작업의 본 단계는 `merge-gate.yml`의 짝 작업(`merge-gate-static`, `merge-gate-app-linux-k`) 본 단계와 이름·명령·환경이 같다(`just base="$BASE" check-gate static`, `just base="$BASE" check-gate app-linux k/4`) | 검사 내용은 justfile 레시피 하나에만 있다. 두 워크플로는 같은 레시피를 같은 인자로 부르므로 검사 범위가 어긋나지 않는다 | `merge-gate.yml`에 PR 이벤트 더하기(macOS 작업까지 돌고, 필수 검사 이름 `merge-gate`가 PR 커밋에 생긴다. 정책 `event:merge-gate-push-only`가 막는다), 재사용 워크플로(정책이 `workflow_call`과 작업 단위 `uses`를 허용하지 않는다), PR용 새 레시피 |
| 다섯 작업은 `if: github.event_name == 'pull_request'`로 PR에서만 돈다 | `merge/**` 푸시에서는 `merge-gate.yml`이, `master` 푸시에서는 `macos`의 전체 `just check`가 같은 검사를 돈다. 두 번 돌지 않는다 | 푸시에서도 돌기 |
| 다섯 작업은 `linux` 집계의 `needs`에 넣지 않고 이름을 `pr-`로 시작한다 | 푸시 실행에서 건너뛴 작업은 `skipped`라 닫힌 집계 `linux`가 실패한다(ADR 0214). 정책은 `linux-`로 시작하는 모든 작업이 `linux`의 `needs`와 같기를 요구한다. 필수 검사 넷(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`)의 이름과 집계는 바뀌지 않아 ruleset을 바꿀 일이 없다 | `linux` 집계에 넣고 판정에서 PR 전용 작업의 `skipped`를 허용(닫힌 집계를 약하게 한다) |
| 준비 단계는 짝 작업의 `checkout`, `node`, `pnpm`, `tools`, `lefthook`, `hooks`, `range`, `branch checkout`과 같은 정의를 쓰고 `if`만 뺀다. `scope`, 빌드 캐시 세 단계, `cargo-mutants`, `fetch`, `advisory db`는 두지 않는다 | PR 이벤트는 `approval-scope`가 늘 전체 검사로 판정하고 캐시를 복원하지 않는다. 두 레시피는 `cargo-mutants`·권고 DB를 쓰지 않는다. `cargo-mutants` 설치(캐시 없이 약 1.7분 컴파일)를 빼서 PR 작업이 캐시 없는 `linux-test-*`보다 늦게 끝나지 않게 한다 | 짝 작업 단계를 모두 복사 |
| 워크플로 정책에 작업별 조건 표 `jobConditions`(`<워크플로>#<작업>` → 조건)를 더하고, PR 조건은 다섯 작업에만 허용한다. 전역 `conditions`에는 넣지 않는다 | 전역 목록에 넣으면 집계 `merge-gate`의 `if`를 PR 조건으로 바꿔도 통과한다(기존 `ruleset-merge-gate.test.mjs`가 이를 거부한다). 단계의 `if`와 다른 작업은 여전히 전역 목록만 본다 | 전역 조건 목록에 추가 |
| 계약 테스트 `harness/ci/tests/pr-node-checks.test.mjs`가 고정한다. (1) `merge-gate.yml`의 ubuntu 작업마다 PR 작업이 하나씩 있고, 시간 제한이 같으며, 양쪽 단계를 서로 대조한다. 짝 작업의 단계에서 명시적 허용 목록(`scope`, `build cache guard`, `build cache`, `build cache times`, `cargo-mutants`, `fetch`, `advisory db`, `checked`, 모두 짝 작업에 있어야 한다)을 뺀 이름 순서가 PR 작업의 단계 이름 순서와 같고, 남은 각 단계는 `if`만 빼고 정의가 같다. 어느 쪽에서 단계가 늘거나 줄거나 바뀌어도 실패한다. (2) PR 작업은 ubuntu에서 돌고 `linux` 집계 밖이며 캐시 단계가 없다. (3) PR 조건은 그 다섯 작업에만 허용된다 | `merge-gate.yml`의 ubuntu 조각 수나 명령이 바뀌면 PR 작업을 함께 바꾸지 않는 한 `merge-gate-hooks`가 실패한다 | |

### PR CI에 들어가지 않는 병합 검사

| 작업 | 러너 | PR에서 돌지 않는 이유 |
|---|---|---|
| `merge-gate-hooks` (`tsc-violations`, 훅·하네스 CI Node 테스트) | macos-15 | `harness/claude-hooks/tests/agent-stop.test.mjs`의 `sandboxTest`가 macOS `sandbox-exec`가 없으면 `SANDBOX_RUNTIME=1`을 단언해 리눅스에서 실패하고, `tsc-violations`는 대소문자를 구분하는 파일 시스템에서 결과가 달라진다(ADR 0214). macOS로 돌리면 PR 푸시마다 계정 동시 5개 한도의 한 자리를 쓰고, 병합 검사의 macOS 작업 넷과 `diff-mutants-macos`가 줄을 서 병합 시간이 는다 |
| `merge-gate-app-1..2` (화면 감사 등 macOS 앱 테스트) | macos-15 | 같은 macOS 동시 한도 |
| `merge-gate-macos-rust` | macos-15 | 같은 macOS 동시 한도 |

훅·하네스(`.claude/hooks`, `harness/**`, `.github/**`, `justfile`)를 바꾸는 PR은 푸시 전에 로컬에서 `just base=<기준 커밋> check-gate hooks`를 돈다.

## 결과

- PR CI에 ubuntu 작업 다섯이 더해진다. 이전 PR CI는 `linux-*` 아홉과 집계 하나였다.
- 예상 시간: 캐시 없는 PR 실행에서 `pr-app-linux-k`는 준비 약 1분, `require-base`의 xtask 빌드 1~2분, `pnpm install`·`vite build` 약 0.5분, 테스트 1~2.5분(병합 검사 실측 66~158초)으로 4~5분, `pr-static`은 xtask 빌드 뒤 `gate-static` 본 단계(병합 검사 실측 131~190초)로 5~6분을 예상한다. 둘 다 캐시 없는 `linux-test-*`(최근 최장 451초)보다 짧아 PR CI 전체 시간(7.8~8.8분)은 거의 늘지 않는다. 실측은 아래 "측정"에 적는다.
- 공개 저장소라 ubuntu 러너 사용량은 비용이 없다. macOS 러너를 더 쓰지 않으므로 병합 검사의 대기는 늘지 않는다.
- PR 작업은 필수 검사가 아니다. 실패는 PR 화면에 보이지만 `master` 갱신을 막는 것은 여전히 `merge/**` 푸시의 필수 검사 넷이다.
- 기존 테스트는 바꾸지 않았다.

## 측정

PR #42 자신의 CI 실행(47699074370, 2026-12-06 20:40~20:48 UTC, 캐시 없음)에서 쟀다.

| 작업 | 시간 | 내용 |
|---|---|---|
| `pr-static` | 3분 42초 | `gate-static` 통과 |
| `pr-app-linux-1..4` | 2분 3초 / 2분 57초 / 2분 7초 / 2분 8초 | 앱 Node 테스트 112 / 272 / 190 / 141건, 합 715건 통과(로컬 `--platform-neutral` 715건과 같다) |
| 가장 긴 작업 `linux-test-3` | 8분 8초 | 이 변경과 무관 |
| `ci.yml` 실행 전체 | 8분 33초 | 이전 PR 실행 여덟 번 7.8~8.8분과 같은 범위 |

PR 작업은 예상(4~6분)보다 짧았고 모두 캐시 없는 `linux-*`보다 먼저 끝나, PR CI 전체 시간은 늘지 않았다.

## 알려진 빈틈

- `merge-gate-hooks`(`tsc-violations`, claude·codex·antigravity 훅 테스트, `harness/ci/tests`)는 PR에서 돌지 않는다. macOS `sandbox-exec`·대소문자 구분 파일 시스템 의존과 macOS 동시 실행 한도 때문이다. 훅·하네스를 바꾸는 PR은 푸시 전에 로컬에서 `just base=<기준 커밋> check-gate hooks`를 돌아야 하고, 돌리지 않으면 실패가 `merge/**` 병합 검사에서야 드러난다.
- `merge-gate-app-1..2`(macOS 앱 테스트 11개)와 `merge-gate-macos-rust`도 PR에서 돌지 않는다.
- PR 작업은 `cargo-mutants`·`fetch`·`advisory db` 준비 단계를 두지 않는다. 앞으로 앱 Node 테스트나 정적 검사가 이 도구를 쓰게 되면 PR 작업만 실패한다. 놓치는 방향이 아니라 PR에서 거짓 실패가 나는 방향이다.
- PR 작업은 집계 없이 각자 검사로 보이고 필수 검사가 아니므로, PR 작업이 실패한 채로도 메인이 병합 브랜치를 만들 수 있다. 그때 같은 실패는 `merge-gate`에서 다시 걸린다.
