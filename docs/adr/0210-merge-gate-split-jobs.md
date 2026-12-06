# ADR 0210: merge-gate의 macOS 전체 검사를 두 작업으로 나눠 동시에 돌리고 merge-gate는 닫힌 집계 작업으로 둔다

- 상태: 대체됨(ADR 0214, 2026-12-06). 집계 판정 방식은 ADR 0214가 이어받는다
- 날짜: 2026-12-05
- 결정한 사람: 사용자(2026-12-05 "검사 범위는 그대로 두고 병렬화만으로 macOS 전체 검사를 줄인다"), 조정자 답변(설계 A: 러너 안 동시 실행을 버리고 `merge-gate.yml` 안에서 작업을 나눈다)
- 관련 작업: CI 병렬화(`ci/parallel-check`), 하네스 강화 ② ADR 0208, 느린 테스트 예약 실행 ADR 0209
- 반영한 문서: `justfile`, `.github/workflows/merge-gate.yml`, `harness/ci/merge-gate-verdict.mjs`, `harness/ci/remote-check.mjs`, `harness/ci/workflow-policy/check.mjs`, `harness/ci/workflow-policy/policy.json`, `harness/check-list/justfile.json`, `harness/ci/tests/merge-gate-split.test.mjs`, `harness/screen-audit/build.mjs`, `harness/screen-audit/run.mjs`, `harness/ci/index-clone.mjs`, `docs/harness.md` 1.1·1.2, `docs/workflow.md` 2.8·2.9, `docs/measurements/parallel-check.md`

## 맥락

`merge/**` 푸시의 macOS 전체 `just check`는 58~84분 걸렸다(측정은 `docs/measurements/parallel-check.md`). 단계는 한 줄로 돈다. 앱 Node 테스트(22~27분), nextest(15~20분), 커버리지(6분), 하네스 Node 테스트(6분), Rust 정적 검사(5분) 순이다.

GitHub의 `macos-15` 러너는 arm64 3코어·7GB다. 처음에는 한 러너 안에서 네 묶음을 동시에 돌렸다. 결과는 67.5분이었고 시간 제한 실패가 두 건 났다(빌드 잠금을 기다린 `settings.test.mjs`, `waitFor` 시간 초과가 난 U-22 화면 테스트). 묶음 하나하나가 이미 코어를 다 쓰고 있어서 겹쳐도 빨라지지 않고 느린 테스트만 시간 제한에 걸렸다.

동시 실행을 시험하다 함께 돌면 깨지는 공유 자원 두 곳을 찾았다.

1. 화면 감사(`harness/screen-audit`)가 고정 폴더에 빌드하고 고정 포트를 썼다. 실행 둘이 겹치면 서로의 빌드를 지운다.
2. `index-clone`이 원본 저장소의 색인을 그대로 `GIT_INDEX_FILE`로 써서, 같은 저장소에서 다른 git 명령이 돌면 `index.lock` 충돌이 났다.

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| `merge-gate.yml`의 macOS 작업을 `merge-gate-ts`(`just check-gate-ts`)와 `merge-gate-rust`(`just check-gate-rust`) 두 러너로 나눠 동시에 돌린다 | 3코어 러너 안에서는 겹쳐도 빨라지지 않는다. 러너를 나누면 실제 계산 자원이 두 배가 된다 | 한 러너 안에서 네 묶음 동시 실행(측정상 빨라지지 않고 시간 제한 실패), 세 작업 분할(정적 검사 몫이 5분뿐이라 준비 시간만 한 번 더 든다) | 조정자 답변 2026-12-05 |
| `check-gate-ts`는 temp-audit 아래에서 기존 `check-ts`를, `check-gate-rust`는 temp-audit 아래에서 새 `check-rust`를 돈다. `check-audited`와 `check-rust`는 본문이 없고, 같은 공통 레시피 `check-rust-body`(속성 `STOCK_COPILOT_PROPTEST_CASES=4096`)를 마지막 선행 작업으로 부른다. 그 앞에 `check-audited`는 `check-ts`를, `check-rust`는 `check-rust-setup`(설치와 vite build)을 둔다(통합 병합 2차에서 복제 본문을 공통 레시피로 정리) | 두 작업을 합치면 `just check`와 단계가 같다. 빠지거나 밤으로 미룬 검사는 없다. 각 작업은 따로 임시 폴더 감사를 받는다 | `check`·`check-audited`를 쪼개 다시 쓰기(기존 xtask 테스트가 고정한 목록을 바꿔야 한다) | |
| `harness/ci/tests/merge-gate-split.test.mjs`가 `check-audited`·`check-rust`의 선행 작업 목록(둘 다 `check-rust-body`로 끝남)과 빈 본문·속성, `check-gate-*`와 `check`의 일치를 고정한다 | 본문이 한 곳에만 있어 한쪽만 바뀌는 표류가 생길 수 없다. ADR 0209의 느린 테스트 선택은 `check-rust-body` 한 곳만 바꾼다 | | |
| 필수 검사 이름 `merge-gate`는 하나로 둔다. `merge-gate`는 두 작업을 `needs`로 받고 `if: always()`로 도는 Ubuntu 집계 작업이다. `harness/ci/merge-gate-verdict.mjs verdict`가 두 작업 결과가 모두 `success`이고 각 작업 마지막 `checked` 단계가 `checked=yes`를 냈으며 두 작업의 `heavy` 판정이 같을 때만 통과한다 | `always()`가 없으면 앞 작업이 실패할 때 `merge-gate`가 `skipped`가 되어 필수 검사에서 통과로 친다. `checked` 출력은 작업이 끝까지 돌았다는 증거다. `skipped`·`cancelled`·출력 없음은 모두 실패다 | 두 작업을 각각 필수 검사로 걸기(ruleset 이름을 바꿔야 하고 ADR 0208과 어긋난다), 셸 `echo`로 판정(정책의 명령 허용 목록이 막는다) | 조정자 답변 2026-12-05 |
| 워크플로 정책은 `merge-gate.yml`의 `merge-gate` 작업에만 `always()`를 허용하고, 그 작업의 `needs`가 다른 모든 작업과 같아야 한다(`needs:merge-gate-verdict`) | 작업이 더해지거나 `needs`에서 빠지면 집계를 건너뛰고 통과하는 길이 생긴다 | `always()`를 조건 목록에 일반 허용 | |
| `remote-check`는 `merge-gate.yml`에서 세 작업을 모두 요구한다. 필수 단계는 `merge-gate-ts`의 `branch checkout`·`just check-gate-ts`·`checked`, `merge-gate-rust`의 `branch checkout`·`just check-gate-rust`·`checked`, `merge-gate`의 `verdict`다 | 원격 증거의 범위가 나누기 전과 같다 | | |
| 화면 감사는 실행마다 `mkdtemp` 빌드 폴더와 0번 포트를 쓰고, `index-clone`은 원본 색인을 임시 폴더에 복사해 그 사본을 `GIT_INDEX_FILE`로 쓴다 | 러너 안 동시 실행은 버렸지만 같은 저장소에서 검사와 다른 git 명령이 겹치는 일은 로컬에서도 생긴다. 격리로 고치며 검사를 빼지 않는다 | 순서 실행으로만 막기 | |
| `master` 푸시의 `ci.yml` `macos`는 나누지 않고 한 작업으로 둔다 | `master` 푸시는 이미 `merge/**`에서 같은 SHA를 검사한 뒤의 사후 검사라 기다리는 사람이 없다. 나누면 푸시마다 macOS 준비(약 2분)와 러너 하나를 더 쓰고, 같은 시각 `merge/**` 검사와 macOS 동시 실행 한도를 나눠 쓴다 | 같은 분할 적용 | |

## 결과

- 병합 게이트의 macOS 벽시계 시간이 `max(check-ts 몫, check-rust 몫) + 준비`로 준다. 같은 시각 측정에서 86.1분이 47.8분이 됐다(`docs/measurements/parallel-check.md`).
- macOS 러너 시간의 합은 준비 한 번만큼(측정 2.8분) 늘어난다.
- 기존 CI 계약 테스트(`clean-workflows`, `h52-ci-contract`, `h52-remote-check`, `h52-review3`, `h63-diff-mutants`, `ruleset-merge-gate`)는 작업 이름이 바뀌어 고쳐야 한다. 기존 테스트라 사용자 서명 커밋으로 넣을 patch `docs/measurements/parallel-check-tests.patch`로 남겼다.
- `harness/claude-hooks/hashes.json`과 Codex 허용 목록은 사용자가 다시 만든다.
