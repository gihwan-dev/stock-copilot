# ADR 0230: Antigravity·Codex 훅은 git을 한 번만 띄우고, 이미 확인한 git 사실은 파일에서 읽는다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시(Antigravity 훅 지연, 2026-12-07: 원인을 측정으로 찾고, 판정은 한 건도 바꾸지 않고, 부하 중에도 훅 한 번을 1~2초 안에 끝낸다)
- 관련 작업: `gihwan-dev/agy-hook-latency`, ADR 0228(작업 사본 소속 판정 비용), ADR 0021(Codex 어댑터), ADR 0211(하네스 쓰기 모드)
- 반영한 문서: `harness/codex-hooks/session.mjs`(`sessionProject`, `headBranch`, `sharesGitDirectory`), `.claude/hooks/lib/project.mjs`(`settledMainCommon`, `worktreeIndex`, `lazyProject`, `loadProject`), `harness/antigravity-hooks/{dispatch,adapter}.mjs`, `harness/codex-hooks/dispatch.mjs`, `harness/codex-hooks/tests/session-cost.test.mjs`, `harness/antigravity-hooks/tests/hook-cost.test.mjs`, `harness/claude-hooks/hashes.json`, `.codex/config.toml`, `docs/harness.md` 7.3, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

봇이 주 작업 사본(master `4188aa18`)에서 Antigravity 훅을 직접 쟀다(2026-12-07 15:48 무렵, 1분 부하 평균 약 14). 가장 짧은 거부 경로(`echo '{}' | node harness/antigravity-hooks/dispatch.mjs PreToolUse`)가 77.8초, 24.8초, 40.0초였다. CPU 시간은 user 0.06초, sys 0.04초뿐이었다. 한도는 30초다(`.agents/hooks.json`). 같은 때 Claude `guard-bash.mjs`는 0.05~2.1초였다.

단계별로 다시 쟀다(16:00 무렵, 1분 부하 11~42, 5초마다 훅·대조군을 번갈아 실행).

| 관찰 | 값 |
|---|---|
| 훅 한 번의 단계(평소) | node 시작 15ms, 모듈 가져오기 10~18ms, 세션 확인(git 4번) 27~32ms, 판정(git 2번) 1~16ms. 합계 52~77ms |
| 멈춘 순간 | 훅 안의 `git rev-parse` 한 번 7,676ms. 대조군 `node -e 0` 7,721ms와 1,720ms. 같은 순간 `/usr/bin/true`는 14ms 이하 |
| 파일 읽기 | node 안에서 주 작업 사본의 `.git/HEAD`·`rules.json` 읽기 1,900회 중 최대 29ms |
| 멈춤 빈도 | 8분에 3번, 30초 안에 몰려서. 그 밖에는 실행 파일 하나를 띄우는 데 p99 27~63ms |

멈춤은 훅 코드가 아니라 실행 파일(node, git)을 띄우는 순간에 생긴다. 계산은 그대로이고 기다리기만 한다. 같은 때 `syspolicyd`가 CPU 170~196%, 보안 확장(Endpoint Security)이 67%를 썼다. 멈춤 자체의 OS 원인은 확정하지 못했다.

훅 한 번이 띄우는 자식 프로세스 수를 셌다(연결 작업 사본, 실제 저장소).

| 훅·입력 | git 자식 프로세스 |
|---|---|
| Antigravity PreToolUse(입력 오류·`read_file`·`run_command echo ok`·`edit_file`) | 6 (세션 `rev-parse` 3, 주 작업 사본 공통 폴더 1, 브랜치 `symbolic-ref` 1, 역할 표시용 `rev-parse --absolute-git-dir` 1) |
| Antigravity PostToolUse | 4 (세션 확인만, 결과는 항상 `{}`) |
| Codex PreToolUse(`echo ok`, `apply_patch`) | 4 |
| Claude guard-bash `echo ok` | 0 (ADR 0228) |

여기에 훅 래퍼의 `/usr/bin/git`(xcrun을 거쳐 git을 다시 띄움)과 node가 더해진다. 멈춤 한 번이 약 7.7초이므로, 래퍼까지 띄우는 프로세스가 9~10개인 Antigravity 훅은 멈춤이 몰리면 수십 초가 된다. 77.8초·24.8초·40.0초는 7.7초의 약 10배·3배·5배다. 그 순간을 다시 재지는 못했으므로 이 대응은 추정이다. 같은 때 Claude 훅이 빨랐던 것도, ADR 0228 이후 git을 띄우지 않는다는 점과 맞는다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `sessionProject`는 `git rev-parse --absolute-git-dir --show-toplevel --path-format=absolute --git-common-dir` 한 번으로 세 값을 얻는다. 실패하거나 출력이 정확히 세 줄이 아니거나 빈 값이 있으면 옛 세 호출을 그대로 한다 | `--path-format=absolute`는 뒤 옵션에만 걸리므로 앞 두 값은 옛 단독 호출과 같은 형식이다. 실패 경로는 옛 호출이 그대로 돌아 오류 문구도 같다 | 세션 정보를 상태 폴더에 캐시(작업 사본이 바뀌면 낡은 값으로 판정하고 캐시가 새 보호 대상이 된다), git 폴더 찾기를 파일 읽기로 다시 만들기(대소문자·심볼릭 링크·`core.worktree`에서 git과 같은 문자열을 보장하기 어렵다) |
| 세션이 얻은 공통 폴더가 `<프로젝트 루트>/.git`과 같은 실제 폴더이고 다음을 모두 만족할 때만 `worktreeIndex`가 그 값을 쓴다. 디렉터리이고, `commondir`·`config.worktree`가 없고, `HEAD`가 일반 파일이며 git이 받는 형식(`ref:` + git 공백 + `refs/`, 또는 40자리 16진수)이고, `objects`·`refs`에 실행 권한으로 접근할 수 있고, 루트와 `.git`의 소유자가 현재 사용자(루트 사용자 제외)이고, `config`에 `include`가 없다. 아니면 옛 `git rev-parse` | git이 `<루트>`에서 `.git`을 저장소로 받아들이는 조건(`is_git_directory`, 소유자 검사)을 그대로 확인한다. 세션 호출이 같은 `config`를 읽고 성공했으므로 저장소 형식 오류는 없다 | 세션 공통 폴더를 조건 없이 쓰기(분리된 git 폴더에서 옛 판정과 갈린다) |
| Antigravity 판정의 브랜치는 판정 대상 루트가 세션 루트일 때 세션 git 폴더의 `HEAD`에서 읽는다. `HEAD`가 일반 파일이고 정확히 `ref: refs/heads/<이름>\n`이며, 이름이 평범하고(영숫자·`._/-`, `..`·`//`·`/.`·`.lock`·끝 `.`·`/` 없음, `refs/`·`heads/`·`tags/`·`remotes/`·`worktrees/`·`main-worktree/`로 시작하지 않음, 대문자만으로 된 이름 아님), `--short`를 모호하게 만드는 `<이름>`·`refs/<이름>`·`refs/tags/<이름>`이 파일로도 packed-refs로도 없고, 브랜치 파일이 심볼릭 참조가 아니고, reftable 저장소가 아닐 때만이다. 아니면 옛 `git symbolic-ref --quiet --short HEAD` | git의 `--short`는 앞 규칙(`%s`, `refs/%s`, `refs/tags/%s`)에 같은 이름이 있을 때만 이름을 길게 쓴다. 이 셋이 없으면 결과는 이름 그대로다. 브랜치가 다른 브랜치를 가리키면 git은 끝까지 따라가므로 읽지 않는다 | 브랜치 줄임 규칙 전부를 다시 만들기(검증 범위가 커진다) |
| 역할 표시(`stock-copilot-role`)를 찾는 git 폴더는 판정 대상 루트의 `.git`이 세션 git 폴더와 같은 실제 폴더를 가리킬 때만 세션 값을 쓴다(`.git`이 디렉터리이거나 `gitdir: <절대 경로>\n` 파일). 아니면 옛 `git rev-parse --absolute-git-dir` | 표시는 그 폴더 안 파일의 내용이므로 같은 폴더면 값이 같다 | 세션 git 폴더를 조건 없이 쓰기 |
| Antigravity PostToolUse는 이벤트가 일치하면 세션을 만들지 않고 `{}`를 낸다. CLI 인자와 입력의 이벤트가 다르면 옛 경로(세션 → 불일치 거부)를 그대로 탄다 | 옛 코드도 세션 성공·실패와 관계없이 `{}`를 냈다. 표준 출력은 같고, 세션 실패 시 표준 오류 한 줄만 사라진다 | 세션 확인 유지(결과에 쓰지 않는 git 4번) |
| Antigravity·Codex 디스패치도 guard-bash처럼 2초 이상 걸리면 `hook-timing.jsonl`에 한 줄 남긴다(`antigravity`·`codex`, 단계 `session`·`decide`·`git <하위 명령>`) | 다음에 느려지면 어느 단계가 기다렸는지 바로 보인다. 출력 뒤에 기록하고 실패는 삼킨다 | 기록 없음 |
| 훅 시간 제한(30초)과 래퍼의 `/usr/bin/git` 한 번은 그대로 둔다 | 래퍼는 주 작업 사본의 디스패치 경로를 찾으려고 git이 필요하다. 제한을 올리면 멈출 뿐이다 | 래퍼에서 git 빼기(작업 사본 루트를 찾는 다른 안전한 방법이 없다), 제한 올리기 |

## 결과

자식 프로세스(git) 수다. node와 래퍼는 빼고 셌다.

| 훅·입력 | 전 | 후 |
|---|---|---|
| Antigravity PreToolUse(위 네 입력) | 6 | 1 |
| Antigravity PostToolUse | 4 | 0 |
| Codex PreToolUse(`echo ok`, `apply_patch`) | 4 | 1 |

같은 입력으로 옛 코드(`origin/master`)와 새 코드를 번갈아 쟀다(16:17~16:42, 1분 부하 19~66, 연결 작업 사본, ms).

COMPARE_TABLE

테스트가 다음을 고정한다.

- `harness/antigravity-hooks/tests/hook-cost.test.mjs`: Antigravity PreToolUse 다섯 입력은 git을 1개(결합 `rev-parse`)만, PostToolUse는 0개 띄운다. 작업 사본을 12개 더해도 같다. 브랜치(기능·태그와 같은 이름·분리된 HEAD·`review/`)와 역할 표시(없음·구현자·리뷰어)와 모델 세 가지의 모든 조합에서, 파일에서 읽은 사실과 git으로 읽은 사실의 PreToolUse·Stop 판정이 같다. 세션 밖 폴더의 PostToolUse는 `{}`이고, 이벤트 불일치는 옛처럼 거부한다.
- `harness/codex-hooks/tests/session-cost.test.mjs`: 결합 호출의 세션이 옛 세 호출과 같다(주 작업 사본과 그 하위·`.git` 안, 연결·중첩 작업 사본, 심볼릭 링크 경로, 밖 폴더, 분리된 git 폴더, 베어 저장소, `core.worktree`). 공통 폴더·브랜치·git 폴더를 파일에서 읽으면 git과 같고, 손상·모호한 구성(분리된 HEAD는 공통 폴더만, 세로 탭 HEAD, `commondir`, `include`, `config.worktree`, 접근 불가 `refs`, `objects` 없음, 같은 이름 태그·packed 태그·`refs/<이름>`·루트 참조, 브랜치 심볼릭 참조, 대문자 이름, 상대 gitdir)에서는 git으로 돌아간다. Codex PreToolUse는 작업 사본 수와 관계없이 git을 1개 띄운다.
- 변이 확인: 모호성 검사를 지우거나, 읽은 브랜치를 바꾸거나, git 폴더 비교를 항상 참으로 바꾸면 위 테스트가 실패한다.

## 남는 한계

- 실행 파일을 띄울 때 수 초씩 멈추는 OS 쪽 원인은 확정하지 못했다. 훅마다 node와 래퍼 git(xcrun 포함), 세션 git 한 번은 남으므로, 멈춤이 몰리면 훅 한 번이 수 초(멈춤 한 번에 약 7.7초)까지 걸릴 수 있다. 다시 30초를 넘으면 `hook-timing.jsonl`의 `antigravity`·`codex` 줄로 단계를 확인한다.
- 전역 git 설정(`~/.gitconfig`)의 조건부 포함이 주 작업 사본에만 깨진 설정 파일을 넣으면, git은 주 작업 사본에서 실패하지만 파일 판정은 공통 폴더를 낸다. 이때는 주 작업 사본에서 git 자체가 동작하지 않는다.
- Stop의 `git status`, 셸 명령의 git 사실(푸시·커밋 판정), Antigravity 저장소 밖 세션 판정은 그대로 git을 띄운다. 드물게 돌거나 판정에 git 실행 결과가 필요한 경로다.
