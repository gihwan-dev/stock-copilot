# ADR 0228: 명령 보호 훅은 작업 사본 목록을 미리 만들지 않고, 경로의 상위 폴더만 확인해 소속을 정한다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시(훅 지연, PR #49), 조정자 답변(2026-12-07: 작업 사본 수에 비례하는 작업을 없애되 판정은 그대로 두고, 느려졌을 때 원인을 알 수 있는 가벼운 진단을 넣는다)
- 관련 작업: `gihwan-dev/hook-latency`(PR #49), ADR 0017(편집·셸 훅), ADR 0021(Codex 어댑터), ADR 0211(하네스 쓰기 모드)
- 반영한 문서: `.claude/hooks/lib/project.mjs`(`worktreeIndex`, `lazyProject`, `loadProject`, `worktreesFor`, `hasWorktree`, `owningWorktree`, `withProject`), `.claude/hooks/lib/timing.mjs`, `.claude/hooks/lib/{paths,bash-guard,post-edit}.mjs`, `.claude/hooks/{guard-bash,guard-edit,post-edit}.mjs`, `harness/codex-hooks/{session,adapter}.mjs`, `harness/antigravity-hooks/{dispatch,adapter}.mjs`, `harness/claude-hooks/hashes.json`, `harness/claude-hooks/tests/hook-cost.test.mjs`, `docs/harness.md` 7.3, `docs/adr/0021-codex-compatible-harness.md`(known-gaps 건수)

## 맥락

2026-12-07 여러 워커의 `guard-bash.mjs`·`guard-edit.mjs`가 10초 제한을 넘겨 `echo ok`까지 막혔다. 봇은 같은 입력으로 훅 한 번에 35~56초를 쟀다(13:17 무렵, review-pr46, 3회 연속). 이때 저장소에는 git 작업 사본이 459개 등록돼 있었다.

훅은 판정에 필요한지와 관계없이 `loadProject`에서 매번 다음을 했다.

- git을 세 번 띄웠다: `rev-parse --git-common-dir`, `worktree list --porcelain`, `ls-tree HEAD docs/adr/`.
- 등록된 작업 사본마다 실제 폴더를 열어 진짜인지 확인했다: lstat, realpath, `.git` 읽기, 관리 폴더 realpath, gitdir 읽기, realpath.

작업 사본 459개에서 훅 한 번은 0.19~0.34초였고, 그중 작업 사본 목록 만들기가 156ms였다. 비용은 작업 사본 수에 비례했다. 35~56초는 재현하지 못했다. 작업 사본 수에 비례하는 파일 접근(450개 폴더를 매번 엶)이 디스크·보안 프로그램 경합과 겹친 것으로 추정한다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `loadProject`(`lazyProject`)는 `worktrees`·`adrs`를 처음 읽을 때 한 번만 만드는 getter로 둔다 | `echo ok`처럼 경로를 쓰지 않는 명령은 두 목록을 읽지 않는다. 그래서 git을 하나도 띄우지 않는다. 읽는 소비자는 옛 `worktreesOf`·`trackedAdrs`와 같은 값을 받는다 | 판정마다 목록을 미리 만들기(옛 방식), 상태 폴더에 목록을 캐시하기(작업 사본의 `.git`이 바뀌면 낡은 값으로 판정하고, 캐시 파일 자체가 새 보호 대상이 된다) |
| 경로가 어느 작업 사본에 속하는지는 `worktreeIndex`가 경로의 상위 폴더를 긴 쪽부터 확인해 정한다. 후보 하나의 판정은 다음과 같다. (1) 훅 루트면 소속. (2) 공통 폴더를 못 얻으면 비소속. (3) 공통 폴더의 부모면 공통 폴더 이름이 `.git`일 때 기존 주 작업 사본 검사로 정한다. (4) 그 밖은 기존 `linkedWorktreeIsGenuine`이 실패하면 비소속이다. 통과했고 관리 폴더 gitdir 원문에서 git과 같은 끝 공백(공백·탭·LF·CR)만 지운 값이 `<후보>/.git`과 같으면 소속이다 | 비용이 경로 깊이에 비례하고 작업 사본 수와 무관하다. 공통 폴더를 얻는 `git rev-parse` 한 번만 남는다. 진짜 여부 검사는 옛 함수를 그대로 쓴다 | `git worktree list`를 직접 파일 읽기로 바꾸기(여전히 작업 사본 수에 비례한다), 세션 작업 사본만 보기(다른 작업 사본으로의 쓰기를 판정하지 못한다) |
| (3)에서 공통 폴더 이름이 `.git`이 아니거나, (4)에서 gitdir 원문이 정확히 같지 않으면 옛 전체 목록(`git worktree list` + 진짜 검사)으로 판정한다 | git이 그 작업 사본을 다른 문자열로 나열하는 경우(끝 `/`, 세로 탭·폼 피드, 상대 경로, 심볼릭 링크 경로)에도 판정이 옛 판정과 같다. 정상 구성에서는 이 폴백이 일어나지 않는다 | 폴백 없이 새 규칙만 쓰기(드문 구성에서 옛 판정과 갈린다) |
| 끝 공백 집합은 git 2.45의 `strbuf_rtrim`(git `isspace`: 공백·탭·LF·CR)과 같게 둔다 | 세로 탭·폼 피드가 붙은 gitdir에서 git은 접미어 `/.git`을 떼지 못한 경로를 나열한다. 그래서 옛 판정은 비소속이다. 새 판정도 비소속(폴백)이어야 같다. 테스트가 여섯 가지 끝 공백을 모두 대조한다 | JS `\s`나 `trim()`(세로 탭·폼 피드까지 지워 새 판정만 소속이 된다. PR #49 리뷰 지적) |
| Claude 편집·셸 쓰기 대상, `post-edit`, 구현자 푸시 판정, Codex `sessionProject`·`actorInput`, Antigravity 소속 작업 사본 찾기·경로 판정은 색인을 쓴다. `{ ...project, ownedWorktree }`는 getter를 펼치는 순간 계산하므로 `withProject`로 바꾼다 | 자주 도는 경로에서 작업 사본 수에 비례하는 작업을 없앤다. 테스트가 배열로 만든 project는 `worktreesFor`·`hasWorktree`·`owningWorktree`가 옛 배열 판정으로 처리하므로 그대로 쓸 수 있다 | `locate`의 서명 바꾸기(기존 테스트가 배열을 넘긴다) |
| guard-bash·guard-edit는 단계(`input`, `project`, `decide`, 각 `git <하위 명령>`)별 소요 시간을 잰다. 전체가 2초 이상이면 상태 폴더의 `hook-timing.jsonl`에 한 줄을 남긴다. `STOCK_COPILOT_HOOK_TIMING=all`이면 항상 남기고 `off`면 남기지 않는다 | 느려진 순간은 드물고 재현이 어렵다. 켜 두지 않아도 느린 순간만 기록된다. 판정을 쓴 뒤 기록하고 실패는 삼키므로 판정이 바뀌지 않는다. 명령 본문과 경로는 남기지 않는다 | 항상 기록(정상 호출마다 파일 쓰기), 표준 오류 출력(Claude Code가 정상 종료한 훅의 표준 오류를 보여 주지 않는다) |
| 시간 제한 10초는 그대로 둔다 | 수정 뒤 훅 한 번은 40~50ms이고 작업 사본 수와 무관하다. 10초를 넘는다면 훅 로직이 아니라 기계가 막힌 것이다. 제한을 올리면 막히는 대신 그만큼 오래 멈출 뿐이다 | 30초로 올리기 |

## 결과

같은 입력으로 연속 5회 잰 값이다(ms).

| 작업 사본 수 | 훅·입력 | 전 | 후 | 자식 프로세스 전→후 |
|---|---|---|---|---|
| 11(실제 저장소) | guard-bash `echo ok` | 66~87 | 38~42 | 3→0 |
| 11(실제 저장소) | guard-edit | 66~76 | 45~76 | 3→1 |
| 451(임시 저장소) | guard-bash `echo ok` | 193~235 | 36~39 | 3→0 |
| 451(임시 저장소) | guard-edit | 195~246 | 43~46 | 3→1 |

`harness/claude-hooks/tests/hook-cost.test.mjs`가 다음을 고정한다.

- 프로세스 수 상한: guard-bash `echo ok`는 자식 프로세스 0개, guard-edit는 1개 이하이며 `git worktree list`를 부르지 않는다.
- 동등성: 다음 구성의 모든 탐침 경로에서 색인과 옛 전체 목록의 `locate`·소속 여부·소속 작업 사본이 같다.
  - 추가 작업 사본, 중첩 작업 사본
  - gitdir 끝 `/`, 끝 공백 여섯 가지
  - 삭제된 작업 사본, 진짜 관리 폴더를 가리키는 가짜 `.git` 파일, 심볼릭 링크로 바꾼 작업 사본, 대소문자만 다른 경로
  - 베어 저장소(`.git` 이름), 분리된 git 폴더
- `bash-cases.json`·`edit-cases.json`의 모든 사례가 지연 계산 project(`lazyProject`)에서도 기대 판정을 낸다.

## 남는 한계

- `node <스크립트>` 명령의 하네스 스크립트 별칭 판정(Claude `scriptMatches`, Antigravity `lockedScriptMatches`)은 여전히 등록된 작업 사본마다 realpath를 부른다. 다른 작업 사본의 심볼릭 링크 별칭까지 잡아야 판정이 같기 때문이다. 리뷰어 정리 대상 확인, `subagent-start`, `reviewer-stop`, `agent-facts`, Antigravity 저장소 밖 세션 쓰기 판정도 전체 목록을 쓴다. 모두 드물게 도는 경로다.
- `git rev-parse`는 성공하는데 `git worktree list`가 실패하는 경우, 옛 판정은 연결 작업 사본을 모두 밖으로 보았다. 새 판정은 진짜인 연결 작업 사본을 소속으로 본다. 셸 쓰기에는 더 엄격한 쪽이다. 이 조합이 일어나는 구성은 찾지 못했다.
- 35~56초 지연의 원인은 측정으로 확정하지 못했다. 다시 일어나면 `hook-timing.jsonl`의 단계별 시간으로 확인한다.
