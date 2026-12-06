# ADR 0219: 워커 세션의 agy·gemini 중첩 실행을 claude·codex와 같은 규칙으로 막는다

- 상태: 확정 (2026-12-07)
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시
- 관련 작업: `gihwan-dev/nested-agent-block` (PR #38 독립 리뷰 발견)
- 반영한 문서: `docs/harness.md` 7.3, `harness/claude-hooks/rules.json`(`commands.denied`·`agentArguments`·`agentArgumentSenders`), `.claude/hooks/lib/bash-guard.mjs`(`WRAPPERS`, 패키지 실행기·`time` 풀기, `orca-launch`·`agent-argument`)
- 개정: 2026-12-07 리뷰 1회차 반영(`orca --agent|--command`, 처리 밖 실행기의 에이전트 이름 인자, `time -p`, `bun --bun x`, 감수하는 것)
- 개정: 2026-12-07 리뷰 2회차 반영(경로 인자의 `@` 회귀, `orca automations`·`claude-teams`, `bunx`·`pnpx`의 감시 이름, `yarn --cwd`·`bun --cwd`, master 대비 판정 비교)
- 개정: 2026-12-07 자동 보안 리뷰 반영(`orca-launch`가 하위 명령을 앞 두 낱말로만 찾아 `orca --environment local terminal create --command agy` 등이 통과하던 열림을 닫는다. 리뷰 3회차 보충의 `terminal split`, 동적 하위 명령 낱말 사례와 워커 평소 명령 허용 사례를 더한다)
- 개정: 2026-12-07 리뷰 4회차 반영(값을 받지 않는 전역 옵션 뒤 동적 하위 명령 `orca --json "$V" create …`, `--body="$B"` 거부를 감수하는 것에 적는다)

## 맥락

저장소 하네스는 Claude·Codex·Antigravity 세션이 모두 같은 셸 판정 코어(`.claude/hooks/lib/bash-guard.mjs`)와 규칙 원본(`harness/claude-hooks/rules.json`)을 쓴다. Codex 어댑터(`harness/codex-hooks/adapter.mjs`의 `codexPreTool`)는 `decideBash`를 그대로 부르고, Antigravity 어댑터(`harness/antigravity-hooks/adapter.mjs`)는 같은 `bashFindings`·`unwrap`을 쓴다. 중첩 에이전트 실행은 `denied-commands` 규칙(`bash-guard.mjs`의 `commands.denied` 비교)이 막는데, 목록에는 `claude`와 `codex`만 있었다.

agy(Antigravity CLI)와 gemini(Gemini CLI)는 목록에 없어서 세 훅 모두 통과시켰다. 이 저장소는 Gemini CLI용 훅 설정(`.gemini/`)을 두지 않으므로 워커가 `gemini -p …`로 띄운 세션은 저장소 훅 밖에서 파일을 바꿀 수 있다. `agy`도 저장소 밖 폴더를 작업 폴더로 시작하면 ADR 0217의 저장소 밖 세션 판정(쓰기만 막음)이나 훅 없는 세션이 된다.

## 실측

실제 훅 입력(Claude `decideBash`, Codex `codexPreTool`, Antigravity `antigravityPreTool`, 같은 픽스처, 메인·구현자 역할)으로 확인했다.

| 항목 | 명령 | 결과 |
|---|---|---|
| 기준 | `claude -p hi`, `codex exec hi`, `/usr/local/bin/claude -p x`, `npx @openai/codex` | 세 훅 모두 `deny` (`denied-commands`) |
| 빈틈 | `agy`, `gemini -p hi`, `AGY x`, `/usr/local/bin/agy x`, `~/.local/bin/agy x`, `./agy`, `env agy x`, `env FOO=1 gemini -p x`, `command gemini x`, `exec agy x`, `nohup agy x &`, `time gemini x`, `sh -c 'agy x'`, `npx gemini -p x`, `npx @google/gemini-cli -p x`, `pnpm dlx @google/gemini-cli -p x`, `bunx @google/gemini-cli`, `antigravity x` | 변경 전 세 훅 모두 `allow` |
| 같은 부류의 claude·codex 빈틈 | `npx @anthropic-ai/claude-code -p x`, `npx @openai/codex@latest`, `npx codex@1.0`, `yarn dlx claude` | 변경 전 세 훅 모두 `allow` (패키지 이름 `claude-code`, `@버전` 꼬리, `yarn dlx`를 풀지 않았다) |
| 정상 경로 | 저장소 밖 봇 세션의 `orca orchestration worker-start … --agent antigravity`, `orca terminal create --command agy` | 변경 전후 모두 `allow`. 저장소 밖 세션은 `antigravityOutsidePreTool`(ADR 0217)이 판정하고 셸 판정 코어를 쓰지 않는다 |
| 리뷰 2회차 회귀·빈틈 | `pnpm exec /tmp/tools@v2/claude --version`, `npx /tmp/tools@v2/codex`, `npx ./node_modules/@scope/pkg/bin/claude`, `npx ./vendor/x@1/agy chat`, `npm exec -- /opt/a@b/gemini`, `orca automations create --name x --provider antigravity --prompt hi --once` | 2af16658에서 모두 `allow`. 앞의 다섯은 master에서 `deny`(`denied-commands`)였던 회귀다. `@버전` 떼기가 경로 속 `@` 뒤를 잘라 마지막 이름이 `tools`·`x` 등으로 바뀌었다 |
| master 대비 비교 | 이 브랜치 코퍼스 전체와 탐침 3,432건(실행기 13가지 × 경로·스코프·버전 형식 11가지 × 이름 12개 × 메인·구현자)을 master의 `.claude/hooks/lib`·`rules.json`과 이 브랜치로 각각 판정 | 고치기 전: 약해진 판정 96건(`bunx`·`pnpx`가 `git`·`cargo`·`sh`를 넘기는 경우. master는 두 실행기를 몰라 `watched-argument`로 막았고 이 브랜치는 풀어서 `npx git -x`처럼 허용했다). 고친 뒤: 4,574건 중 약해진 판정 0건 |
| 리뷰 1회차 빈틈 | 작업 사본 안 워커의 `orca orchestration worker-start … --agent gemini`·`--agent antigravity`, `orca terminal create --command agy`, `time -p agy`, `tmux new -d gemini`, `screen -dm agy`, `watch gemini`, `parallel agy ::: a`, `launchctl submit -l x -- /usr/local/bin/agy`, `bun --bun x gemini` | 첫 커밋(1a12f2f1)에서 모두 `allow`. 같은 자리에 `claude`를 넣으면 `watched-argument`로 거부됐다 |

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| `commands.denied`에 `agy`, `antigravity`, `gemini`, `gemini-cli`, `claude-code`를 더한다 | 명령 이름 비교는 경로(`basename`)와 대소문자를 이미 정규화하고, `env`·`command`·`exec`·`nohup`·`sudo`·`timeout`·`npx` 등 래퍼와 `sh -c`·here-string 같은 중첩 셸을 이미 푼다. `gemini-cli`·`claude-code`는 npm 패키지(`@google/gemini-cli`, `@anthropic-ai/claude-code`)를 패키지 실행기로 부를 때 남는 이름이다. `antigravity`는 Antigravity 편집기 CLI 이름이자 Orca 에이전트 ID다 | 새 규칙 추가(같은 판정을 두 군데에서 하게 된다) | 위 실측 |
| 패키지 실행기 풀기를 넓힌다: `bunx`·`pnpx`를 `npx`와 같이 풀고, `yarn dlx`·`yarn exec`(`--cwd` 값 건너뜀)·`bun x`(`--bun` 등 앞 옵션 건너뜀)·`npm x`를 푼다. 실행기가 넘기는 첫 낱말이 패키지 이름 모양(`이름@버전`, `@스코프/이름@버전`, 그 밖에 `/`가 없음)일 때만 `@버전` 꼬리(`gemini@latest`, `@google/gemini-cli@0.9.0`)를 떼고 이름을 본다. 경로 인자(`/tmp/tools@v2/codex`, `./vendor/x@1/agy`)는 그대로 둔다. `bunx`·`pnpx`가 넘긴 명령 이름이 `watched` 목록(`git`·`cargo`·`sh` 등)이면 master처럼 `watched-argument`로 거부한다. `yarn --cwd`·`bun --cwd`가 붙으면 작업 폴더를 모르는 것으로 표시해(`cwdUnknown`, `env -C`와 같다) git 별칭을 현재 저장소에서 읽지 않는다 | 이 실행기들은 패키지 이름만으로 에이전트 CLI를 내려받아 실행한다. 풀지 않으면 위 목록을 그대로 지나간다 | `bunx`·`pnpx`를 이름 낱말로만 잡기(`@scope/pkg@ver`를 놓친다), 모든 `@` 뒤 자르기(경로 인자가 풀린다, 리뷰 2회차 회귀) | 위 실측, 리뷰 2회차, CodeRabbit |
| 예약어 `time`(과 `/usr/bin/time`) 뒤의 옵션(`-p`, `-l`, 값을 받는 `-o`·`-f`)을 건너뛰고 명령 이름을 본다 | 전에는 `time -p agy`의 이름을 `-p`로 보아 목록 비교를 지나갔다 | - | 리뷰 1회차 |
| `orca` 호출의 `--agent <id>`(`--agent=<id>`)는 값과 관계없이 새 규칙 `orca-launch`로 거부한다. 하위 명령 `automations create`·`automations edit`·`automations run`·`claude-teams`도 옵션과 관계없이 `orca-launch`로 거부한다. 이 하위 명령은 위치로 찾지 않고 인자 어디든 이어진 두 낱말 `automations`+`create`·`edit`·`run`, 낱말 `claude-teams`가 있으면 거부한다(앞에 `--environment local` 같은 전역 옵션이 붙어도 잡는다). `--command <text>`(`--command=<text>`)는 맨 앞 하위 명령이 정확히 `exec`(브라우저 명령)·`emulator exec`일 때만 풀지 않고, 그 밖에는 모두 값을 중첩 셸 스크립트로 풀어 셸 판정 전체에 넣는다. 값이 없거나 동적이면 `orca-launch`로 거부한다. 동적 인자가 옵션 값 자리가 아닌 곳(첫 정적 위치 낱말보다 앞, 위치 인자, `=`가 붙은 옵션 뒤, `=` 형식 옵션 값)에 있으면 하위 명령·실행 옵션을 확정할 수 없으므로 `orca-launch`로 거부한다 | `orca agent-context --json` 스키마에서 에이전트 세션을 띄우는 옵션은 `--agent`(`worker-start`·`agent launch`·`worktree create`·`account add`·`automations edit` 등 15곳), `--provider`(`automations create`·`automations edit`의 에이전트 ID), `--bot`(`automations create`가 봇의 에이전트로 실행)이다. 자동화는 `--provider`나 `--bot`으로 예약 실행 에이전트를 정하므로 만들기·고치기·지금 실행을 통째로 막는다. `claude-teams`는 현재 터미널에서 Claude 에이전트 팀을 띄운다. Orca가 띄우는 Gemini·다른 에이전트 세션은 이 저장소 훅을 싣지 않을 수 있고, 저장소 안 세션이 `claude`·`codex`·`antigravity`를 띄우는 것도 이미 금지다. 값 목록으로 고르면 Orca가 새 에이전트 ID를 내놓을 때마다 열린다. `terminal create --command`·`terminal split --command`는 그 셸에서 명령을 실행하므로 일반 셸 명령과 같이 본다. 본문 인자(`--body`, `--spec`)는 보지 않으므로 보고·위임 글은 막지 않는다 | `orca`를 `watched` 목록 실행기로 두고 낱말 검사(본문 오탐), 알려진 에이전트 ID만 거부(새 ID에 열린다), `--provider` 옵션만 거부(`--bot`으로 같은 일을 한다) | 리뷰 1회차·2회차, `orca terminal create --help`, `orca agent installed`, `orca automations create --help` |
| 새 규칙 `agent-argument`: 셸 판정이 풀지 못하는 실행기(`handledNames` 밖)의 인자 낱말에 `commands.agentArguments`(`codex`·`claude-code`·`agy`·`antigravity`·`gemini`·`gemini-cli`)가 있으면 거부한다. 단 `commands.agentArgumentSenders`(`gh`·`hub`·`orca`)는 빼고, `claude`는 기존 `watched-argument`가 맡는다 | `tmux`·`screen`·`watch`·`parallel`·`launchctl`·`ssh`·`uvx`·`make` 같은 실행기는 넘겨받은 낱말을 실행할 수 있다. `claude`는 `watched` 목록으로 이미 그렇게 막혔다. `watched`에 바로 넣으면 `gh pr create --body`·`orca orchestration send --body` 본문 낱말까지 막히므로(실제로 `claude`가 그렇다) 보고·댓글 명령은 이 규칙에서 뺀다. `which`·`stat`·`rg`·`git`·`curl` 같은 처리된 명령은 `watched-argument`와 같이 빠진다 | `watched`에 추가(본문 오탐), 실행기마다 래퍼 추가(`watch git status` 같은 기존 사례의 판정 규칙이 바뀐다) | 리뷰 1회차 |
| 저장소 밖 세션(봇 메인, ADR 0217)의 판정은 바꾸지 않는다 | 봇은 저장소 밖에서 `orca`로 워커를 띄우고, 그 세션에는 작업 사본이 붙기 전 저장소 훅이 아예 없었다 | 봇에도 셸 판정 코어 적용(정상 위임 경로와 맞지 않는다) | ADR 0217 |

## 결과

- 세 훅 모두 위 실측의 빈틈 명령을 `denied-commands`·`orca-launch`·`agent-argument`로 거부한다. 메인·구현자·리뷰어 역할 모두 같다. 거부 메시지는 `(docs/harness.md 7.3, ADR 0017·0219)`를 가리킨다.
- 회귀: `harness/claude-hooks/bash-cases.json`에 거부 사례(이름·대소문자·절대·홈·상대 경로, `env`·`env -S`·`command`·`exec -a`·`nohup`·`sudo`·`timeout`·`time -p`·`/usr/bin/time -l`·따옴표·역슬래시, `sh -c`·`zsh -c`·here-string, `xargs`, `npx`·`npm exec|x`·`pnpm dlx|exec`·`pnpx`·`bunx`·`bun x`·`bun --bun x`·`yarn dlx|exec`·`--cwd`, `@버전` 꼬리, `orca … --agent`·`--agent=`·`agent launch`·`worktree create`, `orca terminal create|split --command`·`--command=`·동적 값, `tmux`·`screen`·`watch`·`parallel`·`launchctl`·`ssh`, 구현자·리뷰어 역할)와 허용 사례(`yarn install`, `bun test`, `bun -e`, `npx prettier@3`, `rg gemini docs`, `which agy`, `command -v gemini`, `tmux ls`, `orca … worker-start --terminal`, 본문에 에이전트 이름이 든 `orca orchestration send --body`·`gh pr create --body`·`git commit -m`)를 더했다. master의 기존 사례는 바꾸지 않았다. Codex·Antigravity 동등성 테스트(`parity.test.mjs`)가 같은 코퍼스를 두 어댑터에 돌린다. 새 테스트 `harness/antigravity-hooks/tests/nested-agent.test.mjs`는 실제 `dispatch.mjs` CLI로 작업 사본 안 워커 세션의 거부(이름·패키지 실행기·`time -p`·`bun --bun x`·`orca --agent`·`orca terminal --command`·`tmux`·`screen`·`watch`·`ssh`)와 저장소 밖 봇 세션의 `orca … worker-start --agent`·`agent launch`·`terminal create|split --command` 허용을 확인한다.
- master 대비: 이 브랜치 코퍼스 전체와 패키지 실행기 경로 탐침을 합친 4,574건에서 master보다 약해진 판정은 없다(위 실측). 강해진 판정은 1,886건이다(새 거부).
- 변이: 첫 커밋의 15건(목록 이름 다섯 개, 래퍼 네 개, `npm x`, `@버전`, `yarn --cwd`, `yarn exec`, `bun x`, 스코프 정규식)과 리뷰 반영의 12건(`orca-launch`의 이름 비교·`=` 형식·`--agent` 분기·동적 값·스크립트 넘기기, `agent-argument`의 목록 비교·보내기 명령 제외, `time` 옵션 건너뛰기, `bun` 앞 옵션 건너뛰기, `agentArguments`의 `agy`·`gemini`·`codex` 제거, `agentArgumentSenders`에서 `gh`·`orca` 제거)과 리뷰 2회차의 13건(`@버전` 정규식 두 가지, `yarn`·`bun`의 `--cwd` 표시, `bunx`·`pnpx` 감시 이름 각각, `automations create|edit|run`·`claude-teams` 각각, `--agent` 비교, `terminal` 밖 `--command` 건너뛰기, 하위 명령 접두 비교)과 자동 보안 리뷰 반영의 12건(`automations` 하위 명령 세 개 각각, `claude-teams`, 셸이 아닌 `--command` 하위 명령 두 개 각각, 동적 인자 판정 조건 네 개 각각, 맨 앞 하위 명령 끝 찾기, 동적 인자 판정 끄기)을 코퍼스가 모두 잡았다. 새 CLI 테스트는 `agy`·`gemini`·`gemini-cli` 제거 변이를 잡았다.
- 감수하는 것: 훅이 실린 세션(작업 사본 안 메인·구현자·리뷰어)은 `agy --version`, `gemini --version`, `agy chat …`처럼 에이전트 CLI를 직접 돌려 동작을 재는 일(ADR 0202·0217의 "실측(agy 1.5.x)" 같은 일)을 더는 못 한다. 그런 실측은 사용자나 저장소 밖 세션이 하고, 워커는 결과를 브리프로 받는다. 작업 사본 안 메인 세션도 `orca … --agent`로 워커를 띄우거나 `orca automations`를 만들·고치·실행하지 못한다. 워커 위임과 자동화는 저장소 밖 봇 세션이 한다.
- 감수하는 것: `watched-argument`는 그대로라서 본문 인자에 감시 낱말(`claude`, `npx`, `node`, `cargo`, `git` 등 `rules.json`의 `watched`)이 공백으로 떨어져 들어간 `gh pr create --body …`, `gh pr comment --body …`, `orca orchestration send --body …`가 `watched-argument`로 막힌다(리뷰 1회차 리뷰어와 이 작업의 구현자가 실제로 겪었다). 회피법은 본문을 파일이나 표준 입력으로 넘기는 것(`gh pr create --body-file <파일>`, `gh pr comment --body-file -`, `orca orchestration send --body-file -`에 here-document)이다. 셸 판정은 here-document 본문을 인자 낱말로 보지 않는다. 낱말을 `claude·codex`처럼 붙여 쓰는 것도 통과하지만 본문 뜻이 흐려지므로 파일 방식을 쓴다. 새 `agent-argument`는 `gh`·`hub`·`orca`를 빼므로 이런 오탐을 늘리지 않는다.
- 감수하는 것: `orca`는 옵션마다 값을 받는지 알 수 없어, 첫 정적 위치 낱말(보통 하위 명령)보다 앞에 있는 동적 낱말은 옵션 값이어도 거부한다(`orca --json "$V" create …`에서 `$V`가 `automations`일 수 있다). 같은 이유로 `--body="$B"`처럼 `=` 형식 옵션 값에 변수를 넣으면 `orca-launch`로 거부한다. 회피법은 띄어 쓴 꼴(`--body "$B"`, 하위 명령 뒤에서는 허용)이나 `--body-file -`에 here-document를 쓰는 것이다. 워커의 평소 명령(`orca orchestration reply|send|check|task-update|ask`)은 하위 명령이 먼저 오므로 띄어 쓴 동적 값을 그대로 허용한다.
- 바뀌면 다시 볼 조건: 새 에이전트 CLI 이름이 생기거나, Gemini CLI가 저장소 훅을 싣게 되거나, Orca가 `--agent`·`automations`·`claude-teams`·`terminal --command` 밖의 옵션·하위 명령으로 세션을 띄우게 되거나(2회차에 `--provider`·`--bot`을 놓친 일이 있다), `watched` 판정이 본문 인자를 구분하게 되면 다시 본다.

## 알려진 빈틈

- 이름 판정이다. 다른 이름으로 복사하거나 링크한 에이전트 CLI(`~/bin/a chat hi`, `nohup ~/bin/a &`)는 알아보지 못한다. claude·codex도 같다.
- 인터프리터가 직접 실행하는 CLI 스크립트(`node …/@google/gemini-cli/bundle/gemini.js`)는 막지 않는다. 메인의 스크립트 파일 실행은 원래 내용을 읽지 않는다(H-35).
- 셸 판정이 처리하는 명령으로 분류된 실행기의 하위 실행은 풀지 않는다: `bun run gemini`(`bun`은 인터프리터), `deno run npm:@google/gemini-cli`(`deno`는 인터프리터), `just <레시피>`·`pnpm run <스크립트>`(레시피·스크립트 내용은 읽지 않는다).
- `orca terminal send --text 'agy chat hi' --enter`처럼 이미 열린 터미널에 글자를 쳐 넣는 경로는 막지 않는다. `--text`는 에이전트 프롬프트에 보내는 글에도 쓰여 셸 명령으로 풀면 보고 글까지 막힌다.
- `agent-argument`는 낱말 비교라서 처리 밖 명령이 에이전트 이름을 실행이 아닌 뜻으로 받아도 막는다(거부 쪽 오탐, 리뷰 2회차 확인): `pnpm -C apps/desktop exec vitest run gemini`(테스트 이름 필터), `tar czf out.tgz gemini`, `code gemini`, `pkill -f gemini`, `brew info gemini-cli`, `foo --message "gemini"`. 테스트 필터는 파일 경로(`src/chat/gemini.test.ts`)로 쓰면 통과한다.
- `orca-launch`는 스키마에서 찾은 `--agent`, `automations create|edit|run`, `claude-teams`, `terminal create|split --command`만 본다. 이미 열린 세션이나 터미널에 일을 넣는 `orca orchestration dispatch`(터미널에 과제 보내기)·`orca agent send`·`orca terminal send --text`, 주인 승인 뒤에야 만들어지는 `orca bot create`, MCP 서버 실행 명령을 등록하는 `orca bot tools add`는 막지 않는다. Orca가 새 옵션을 내면 열린다.
- `pnpm -C`·`npm --prefix`는 작업 폴더를 모르는 것으로 표시하지 않아 `pnpm -C <다른 폴더> exec git <별칭>`의 별칭을 현재 저장소에서 읽는다. master부터 있던 동작이고 이 ADR은 새로 푼 `yarn --cwd`·`bun --cwd`만 고쳤다. 기존 사례의 판정을 바꾸지 않기 위해 남긴다.
- `orca`의 동적 낱말 판정은 첫 정적 위치 낱말을 하위 명령으로 본다. 값을 받는 전역 옵션 뒤에 값 없는 옵션을 붙이고 하위 명령을 변수로 숨기면(`orca --environment local --json "$V" create --provider gemini`, `orca --pairing-code p --json "$V" run`에서 `$V`가 `automations`) 첫 정적 낱말이 옵션 값(`local`, `p`)이라 그 뒤의 변수를 옵션 값으로 보고 통과시킨다. 옵션마다 값을 받는지 모르는 판정의 한계이며, 하위 명령을 일부러 변수로 숨겨야만 통한다(리뷰 5회차 확인).
- 저장소 밖 봇 세션은 `agy`·`gemini`를 실행할 수 있다(ADR 0217 범위). 봇이 `orca`로 띄운 워커는 그 작업 사본의 훅을 싣지만, Orca가 Gemini CLI를 워커로 띄우면 그 세션은 저장소 훅을 싣지 않는다.
