# macOS 전체 검사 병렬화 측정 (ADR 0210)

- 날짜: 2026-12-05
- 러너: GitHub `macos-15` arm64, 3코어·7GB
- 범위: 검사 단계는 그대로 두고 병렬화만 바꾼다. 빠진 검사, 밤으로 미룬 검사, 건너뛴 검사가 없다.

## 1. 나누기 전 단계별 시간

| 실행 | `just check` 시간 | 앱 Node 테스트 | 하네스 Node 테스트 | Rust 정적 검사 | nextest | 커버리지 |
|---|---|---|---|---|---|---|
| PR 23 병합 | 57.5분 | 22.1분 | 약 6분 | 약 5분(clippy 1.7, arch-check 2.0) | 15.4분(빌드 3.3 + 실행 12.1) | 5.8분 |
| PR 26 병합 | 73.5분 | | | | | |
| 같은 시각 비교 실행(작업 145656999265) | 84.0분 | 27분 | | | 1201초 | 344초 |

## 2. 한 러너 안 네 묶음 동시 실행(버림)

`just check` 안에서 앱 Node 테스트, 하네스 Node 테스트, Rust 정적 검사와 nextest, 커버리지를 just `[parallel]`로 동시에 돌렸다.

| 항목 | 값 |
|---|---|
| `just check` 시간 | 67.5분(같은 시각 나누기 전 84.0분) |
| 앱 Node 테스트 | 3037초 |
| nextest | 1484초 |
| 실패 | `settings.test.mjs`의 `just lint-file` 실행이 빌드 잠금을 기다리다 ETIMEDOUT, U-22 화면 테스트 `waitFor` 시간 초과 |

3코어에서 묶음 하나가 이미 코어를 다 쓴다. 겹치면 각 묶음이 느려지고 시간 제한이 있는 테스트가 깨진다. 이 설계는 버렸다(작업 브랜치에서 되돌림 `af7134a6`).

시험 중 찾은 공유 자원 문제 두 개는 고쳐서 남겼다.

| 자원 | 문제 | 고침 |
|---|---|---|
| 화면 감사 빌드 폴더와 포트 | 고정 폴더에 빌드하고 고정 포트를 써서 실행 둘이 겹치면 서로의 빌드를 지운다 | 실행마다 `mkdtemp` 폴더(`target/screen-audit-dist-*`, `node_modules/.screen-audit-*`)와 0번 포트, 끝나면 지운다 |
| `index-clone`의 원본 색인 | 원본 저장소 색인을 그대로 `GIT_INDEX_FILE`로 써서 같은 저장소의 다른 git 명령과 `index.lock`이 부딪힌다 | 색인을 임시 폴더에 복사해 사본을 쓰고 끝나면 지운다 |

## 3. 러너 두 개로 나누기(채택)

`merge-gate.yml` 안에서 `merge-gate-ts`(`just check-gate-ts`)와 `merge-gate-rust`(`just check-gate-rust`)를 동시에 돌리고, `merge-gate`가 둘을 닫힌 방식으로 모은다.

측정 브랜치는 둘 다 같은 시각(2026-12-05 13:55 UTC)에 푸시했다. 둘 다 그때의 `master`(`a8f0e001`)를 병합했고, `master`에서 깨져 있던 xtask 테스트 하나를 통합 브랜치(`merge/BATCH-2`)의 고친 파일로 바꿨다. 그래서 두 실행 모두 마지막 `test-diff`에서 그 파일의 변경 1건으로 실패한다. 이 실패는 측정용 준비에서 생긴 것이고 둘에 똑같다.

| 항목 | 나누기 전 `merge/split-before3` | 나눈 뒤 `merge/split-after3` |
|---|---|---|
| 커밋 | `a0b8c955` | `035269a7` |
| 실행 | 47527579249 | 47527579615 |
| 워크플로 벽시계(작업 시작 → 마지막 작업 끝) | **86.1분**(13:55:03 → 15:21:10) | **47.8분**(13:55:02 → 14:42:49) |
| 준비 단계(체크아웃 → `branch checkout`) | 2.3분 | 2.0분(작업마다) |
| 검사 단계 | `just check` 83.7분 | `check-gate-ts` 39.4분, `check-gate-rust` 45.4분(동시) |
| 집계 작업 `merge-gate` | 없음 | 12초 |
| 앱 Node 테스트 | 761 통과 / 0 실패 | 761 통과 / 0 실패 |
| Claude 훅·Codex 훅·Antigravity 훅 테스트 | 91 · 209 · 26 통과 | 91 · 209 · 26 통과 |
| 하네스 CI 테스트 | 191 통과 | 196 통과(새 `merge-gate-split.test.mjs` 5개) |
| nextest | 4877 통과(1387초) | 4877 통과(1024초) |
| 커버리지 | 2545 통과, 위반 없음 | 2545 통과, 위반 없음 |
| temp-audit | before=0 after=0 | 두 작업 모두 before=0 after=0 |
| 실패 | `test-diff` 1건(측정용 파일) | `merge-gate-rust`의 `test-diff` 1건(같은 파일), `merge-gate` 판정이 이를 받아 실패 |

벽시계 시간은 **38.3분(44%) 줄었다**. macOS 러너 시간의 합은 86.1분에서 88.9분(작업 시간 41.4 + 47.5)으로 2.8분 늘고, 집계 작업은 Ubuntu에서 12초 돈다.

`merge-gate-rust`가 병목이다. 그 안은 설치·vite build, `cargo fmt`, clippy 2.7분, deny, arch-check 3.1분, 그 밖의 xtask 정적 검사 4.6분, nextest 23.8분(실행 1024초), 커버리지 9.2분, `test-diff` 1분 순이다. TS 몫은 설치·TS 정적 검사·앱 Node 테스트까지 31.5분, 그 뒤 훅·하네스 Node 테스트 7.9분이다.

로컬(Apple Silicon)에서도 같은 커밋으로 돌렸다. `check-gate-ts`는 562초에 통과했고, `check-gate-rust`는 1211초 동안 nextest 4877·커버리지 2545를 모두 통과하고 같은 측정용 `test-diff` 1건으로만 실패했다.

## 4. `master` 푸시의 `macos`

나누지 않는다. `master` 푸시의 `ci.yml` `macos`는 같은 SHA가 이미 `merge/**`의 `merge-gate`를 통과한 뒤 도는 사후 검사라 기다리는 사람이 없다. 나누면 푸시마다 macOS 준비 2분과 러너 하나를 더 쓰고, 같은 시각 `merge/**` 검사와 macOS 동시 실행 한도를 나눠 쓴다. 줄어드는 시간이 아무도 기다리지 않는 시간이라 이득이 없다.

## 5. 사용자가 할 일

| 할 일 | 내용 |
|---|---|
| 기존 테스트 patch | `docs/measurements/parallel-check-tests.patch`를 사용자 서명 커밋으로 적용한다. 작업 이름이 `merge-gate-ts`·`merge-gate-rust`·`merge-gate`로 바뀐 데 맞춰 `clean-workflows`, `h52-ci-contract`, `h52-remote-check`, `h52-review3`, `h63-diff-mutants`, `ruleset-merge-gate` 테스트를 고친다. 검사용 사본에서 적용 뒤 하네스 CI 테스트 196개가 모두 통과했다 |
| Codex 허용 목록 | `node harness/codex-hooks/config.mjs --write`로 `.codex/config.toml`을 다시 만든다. 바뀌는 줄은 `"docs/adr/0210-merge-gate-split-jobs.md" = "read"` 한 줄이다 |
| 보호 파일 해시 | `node harness/claude-hooks/hashes.mjs`는 0건 실패다. 위 patch를 적용한 뒤 다시 확인한다 |
| ruleset | 필수 검사 이름은 `merge-gate` 그대로다 |
| ADR 0209와 함께 들어갈 때 | ADR 0209가 `check-audited`의 테스트 줄을 바꾸면 `check-rust`도 같게 바꿔야 `merge-gate-split.test.mjs`가 통과한다. 나눈 작업에서 도는 테스트 목록은 `check-ts`·`check-audited`와 같은 줄을 쓰므로 ADR 0209의 느린 테스트 선택과 겹치지 않는다 |
