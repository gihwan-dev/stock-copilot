# ADR 0217: 저장소 밖에서 도는 Antigravity 세션은 저장소 파일 쓰기만 막는다

- 상태: 확정 (2026-12-06)
- 날짜: 2026-12-06
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시
- 관련 작업: `gihwan-dev/antigravity-bot-hook`
- 대체하는 서술: ADR 0211 알려진 빈틈의 "Antigravity 세션의 도구 작업 폴더가 저장소 밖이면 이 저장소의 훅이 그 호출을 계속 거부한다"(작업 공간 목록에 이 저장소 작업 사본이 함께 있는 경우)
- 반영한 문서: `docs/harness.md` 7.4, `harness/antigravity-hooks/dispatch.mjs`, `harness/antigravity-hooks/adapter.mjs`

## 맥락

메인 봇을 Antigravity로 돌리면 봇의 집 폴더(`~/.orca/bots/stock-copilot`, 저장소 밖)가 세션 작업 폴더이고, 봇 밑에 연결된 Orca 작업 공간(저장소 작업 사본)이 세션의 추가 작업 공간으로 붙는다. 이때 봇은 아무 도구도 쓰지 못했고 턴도 끝내지 못했다.

실측(`agy` 1.5.25, 2026-12-06)으로 확인한 Antigravity 동작:

- 세션의 작업 공간마다 그 폴더의 `.agents/hooks.json`을 실행한다. 전역 설정(`~/.gemini/config/hooks.json`)에는 이 저장소 훅이 없다. 그래서 연결된 작업 사본이 붙는 순간부터 그 작업 사본의 저장소 훅이 봇 세션에 걸린다.
- 훅 프로세스의 cwd는 훅 설정이 있는 폴더(`<작업 사본>/.agents`)다.
- 훅 입력의 `cwd`는 세션 작업 폴더(봇 집 폴더)이고, `workspacePaths`는 세션의 작업 공간 전체(`[봇 집 폴더, 작업 사본…]`)다.

그 결과 `dispatch.mjs`는 세션 작업 사본을 훅이 실린 작업 사본으로 잡고, 입력 `cwd`(봇 집 폴더)는 등록된 작업 사본이 아니라서 그대로 두었다. `PreToolUse`는 `toolDirectory`(`harness/codex-hooks/adapter.mjs`)가 봇 집 폴더를 "도구 작업 폴더가 세션 작업 사본 밖이다"로 거부해 `run_command`·`read_file`까지 모두 막혔다. `Stop`은 봇 모델(`gemini-4-carbon-high`)이 구현자 조건을 못 채워 리뷰어로 판정되고, 붙은 작업 사본에 구현 워커의 변경이 있으면 "리뷰어·비판자 작업 사본에 추적 파일 변경이 남아 있다"로 `continue`를 돌려 턴이 끝나지 않았다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 훅 입력 `cwd`가 실제 폴더이고, 같은 저장소의 어떤 등록된 작업 사본 안에도 없으며, `workspacePaths`에 그 `cwd`와 훅이 실린 작업 사본이 함께 있을 때만 "저장소 밖 세션"으로 본다. `workspacePaths`가 없거나 둘 중 하나가 빠지면 지금처럼 훅 프로세스의 작업 사본 기준으로 판정하고 저장소 밖 작업 폴더를 거부한다 | 실측한 Antigravity 입력 모양과 정확히 같은 경우만 연다. 작업 사본 안에서 시작한 워커 세션은 입력 `cwd`가 작업 사본이라 이 길로 들어오지 않는다 | 입력 `cwd`만 보고 열기(호스트 입력이 다르면 열리는 범위가 넓어진다), 봇 집 폴더 경로 이름으로 판정(Orca 배치에 묶인다) |
| 저장소 밖 세션의 `PreToolUse`는 저장소 파일 쓰기만 막는다. 쓰기 도구(`write_file`·`edit_file` 등)의 대상, 셸의 정적 쓰기 대상(리디렉션, `cp`·`mv`·`rm`·`sed -i`·`tee`·`touch` 등 공통 쓰기 명령, 중첩 셸·명령 치환 포함, `cd`·도구 `Cwd` 반영)이 등록된 작업 사본이나 git 공통 폴더 안이면 `outside-session-write`로 거부한다. 예외는 구현자 표시 파일(`<git 공통 폴더>/stock-copilot-role`, `<git 공통 폴더>/worktrees/<이름>/stock-copilot-role`) 하나다. 그 밖의 도구·명령(`orca`, `gh`, `git`, 읽기, 봇 집 폴더 쓰기)은 통과시킨다 | 봇은 코드를 직접 고치지 않고 워커를 띄우고 병합만 한다. 구현자 표시는 ADR 0211에 따라 메인이 쓴다. 작업 사본이 붙기 전 봇 세션에는 저장소 훅이 아예 없었으므로, 저장소 파일 쓰기만 막아도 붙기 전보다 약해지지 않는다. 워커용 읽기·홈 정책(`~/.gemini` 읽기 금지, 작업 사본 밖 메모리 파일 읽기 금지, `dynamic-command` 등)은 봇의 집 폴더·`"${ORCA_CLI_COMMAND:-orca}"` 사용과 맞지 않는다 | 워커 리뷰어 판정을 그대로 적용(`gh`·`git merge`·`"${ORCA_CLI_COMMAND:-orca}"`가 막혀 봇이 일을 못 한다), 메인 역할 판정 적용(`docs/**` 편집이 열린다), 모두 허용(작업 사본 파일 편집이 열린다) |
| 저장소 밖 세션의 `Stop`은 통과시킨다 | 이 세션은 저장소 작업 사본을 소유하지 않는다. 붙은 작업 사본의 변경은 그 작업 사본의 워커 세션이 자기 `Stop`에서 책임진다 | 붙은 작업 사본의 변경 잔류 검사 유지(봇 턴이 끝나지 않는다) |
| 작업 사본 안에서 도는 구현자·리뷰어·비판자 판정은 바꾸지 않는다. 셸 쓰기 대상 수집은 워커 판정과 저장소 밖 세션 판정이 같은 함수(`shellWriteTargetList`)를 쓰도록 나누되, 워커 쪽 결과는 그대로다 | 워커 격리는 약해지면 안 된다 | - |

## 결과

- `toolSession`은 저장소 밖 세션이면 `outsideCwd`를 붙인다. `dispatchEvent`는 그때 `PreToolUse`를 `antigravityOutsidePreTool`로 보내고 `Stop`은 `allow`를 돌려준다. 감사 기록에 `outsideCwd`를 남긴다.
- 새 테스트 `harness/antigravity-hooks/tests/outside-session.test.mjs`: 판정 조건(작업 공간 목록이 없거나 한쪽이 빠진 경우, 없는 폴더, 작업 사본 안 `cwd`), 봇의 `orca`·`gh`·`git`·읽기·메모리 쓰기·표시 파일 쓰기 허용, 작업 사본·주 작업 사본·`.agents/hooks.json`·git 공통 폴더(`config`, `hooks/pre-commit`, 표시 파일 아래 경로) 쓰기 거부, 잘못된 도구 작업 폴더 거부, 변경 있는 작업 사본이 붙은 봇의 `Stop` 통과와 작업 공간 목록 없는 같은 입력·워커의 `Stop` `continue` 유지, 봇 폴더가 함께 붙은 워커 세션의 기존 거부 유지.
- 기존 테스트는 바꾸지 않았다. `orca-workspace.test.mjs`의 "저장소 밖 작업 폴더 거부" 사례는 `workspacePaths`가 없는 입력이라 그대로 거부된다.

## 알려진 빈틈

- 저장소 밖 세션의 셸 판정은 정적 쓰기 대상만 본다. 변수로 만든 경로(`> "$W/x"`), 인터프리터 코드(`python3 -c`, `node -e`), `git apply`·`git checkout`·`git merge` 같은 git 명령으로 작업 사본 파일을 바꾸는 것은 막지 않는다. 봇은 병합을 위해 git을 써야 하고, 작업 사본이 붙기 전에는 저장소 훅이 아예 없었다.
- 저장소 밖 세션에는 워커용 홈 읽기 금지(`~/.ssh`, `~/.gemini` 등)와 토스 실API 명령 차단을 적용하지 않는다. 이 세션의 읽기·네트워크는 사용자 전역 설정이 다룬다.
- 판정은 Antigravity가 보내는 `cwd`·`workspacePaths`를 믿는다. 모델이 이 값을 바꿀 수 있다면 작업 사본 안 세션이 저장소 밖 세션으로 판정될 수 있다. 그래도 저장소 파일 쓰기 거부는 남는다.
- 작업 사본이 여러 개 붙으면 Antigravity는 작업 사본마다 같은 훅을 실행한다. 판정은 같으므로 결과는 바뀌지 않고 실행 시간만 늘어난다.
