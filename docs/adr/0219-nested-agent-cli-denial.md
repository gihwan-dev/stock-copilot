# ADR 0219: 워커 세션의 agy·gemini 중첩 실행을 claude·codex와 같은 규칙으로 막는다

- 상태: 확정 (2026-12-07)
- 날짜: 2026-12-07
- 결정한 사람: 메인 봇(stock copilot, 주인 위임)의 과제 지시
- 관련 작업: `gihwan-dev/nested-agent-block` (PR #38 독립 리뷰 발견)
- 반영한 문서: `docs/harness.md` 7.3, `harness/claude-hooks/rules.json`(`commands.denied`), `.claude/hooks/lib/bash-guard.mjs`(`WRAPPERS`, 패키지 실행기 풀기)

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
| 정상 경로 | 저장소 밖 봇 세션의 `orca orchestration worker-start … --agent antigravity` | 변경 전후 모두 `allow`. 저장소 밖 세션은 `antigravityOutsidePreTool`(ADR 0217)이 판정하고 `denied-commands`를 적용하지 않는다 |

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| `commands.denied`에 `agy`, `antigravity`, `gemini`, `gemini-cli`, `claude-code`를 더한다 | 명령 이름 비교는 경로(`basename`)와 대소문자를 이미 정규화하고, `env`·`command`·`exec`·`nohup`·`sudo`·`timeout`·`npx` 등 래퍼와 `sh -c`·here-string 같은 중첩 셸을 이미 푼다. `gemini-cli`·`claude-code`는 npm 패키지(`@google/gemini-cli`, `@anthropic-ai/claude-code`)를 `npx`로 부를 때 남는 이름이다. `antigravity`는 Antigravity 편집기 CLI 이름이다 | 새 규칙 추가(같은 판정을 두 군데에서 하게 된다) | 위 실측 |
| 패키지 실행기 풀기를 넓힌다: `bunx`·`pnpx`를 `npx`와 같이 풀고, `yarn dlx`·`yarn exec`(`--cwd` 값 건너뜀)·`bun x`·`npm x`를 푼다. 실행기가 넘기는 첫 낱말의 `@버전` 꼬리(`gemini@latest`, `@google/gemini-cli@0.9.0`)를 떼고 이름을 본다 | 이 실행기들은 패키지 이름만으로 에이전트 CLI를 내려받아 실행한다. 풀지 않으면 위 목록을 그대로 지나간다 | `bunx`·`pnpx`를 watched 목록으로 잡기(이름이 낱말로만 걸려 `@scope/pkg@ver`를 놓친다) | 위 실측 |
| `watched` 목록(원격·미지 실행기에 넘기는 낱말 검사)에는 agy·gemini를 넣지 않는다. codex와 같다 | `watched`는 공백으로 나눈 모든 인자 낱말을 본다. `gh pr create --body`·`orca orchestration send --body` 본문에 `gemini`가 낱말로 들어가면 막힌다. 실제로 `claude`는 이미 그렇게 막힌다 | `watched`에 추가(보고·PR 본문을 막는다) | `ssh host claude`, `gh pr create --body "run claude here"` 실측 |
| 저장소 밖 세션(봇 메인, ADR 0217)의 판정은 바꾸지 않는다 | 봇은 저장소 밖에서 `orca`로 워커를 띄우고, 그 세션에는 작업 사본이 붙기 전 저장소 훅이 아예 없었다 | 봇에도 `denied-commands` 적용(정상 위임 경로와 맞지 않고 이번 빈틈과 관계없다) | ADR 0217 |

## 결과

- 세 훅 모두 위 실측의 빈틈 명령을 `denied-commands`로 거부한다. 같은 규칙이라 메인·구현자·리뷰어 역할 모두 거부한다.
- 회귀: `harness/claude-hooks/bash-cases.json`에 거부 사례(이름·대소문자·절대·홈·상대 경로, `env`·`env -S`·`command`·`exec -a`·`nohup`·`sudo`·`timeout`·따옴표·역슬래시, `sh -c`·`zsh -c`·here-string, `xargs`, `npx`·`npm exec|x`·`pnpm dlx|exec`·`pnpx`·`bunx`·`bun x`·`yarn dlx|exec`·`--cwd`, `@버전` 꼬리, 구현자·리뷰어 역할)와 허용 사례(`yarn install`, `bun test`, `npx prettier@3`, `rg gemini docs`, `orca … --agent antigravity`)를 더했다. Codex·Antigravity 동등성 테스트(`parity.test.mjs`)가 같은 코퍼스를 두 어댑터에 돌린다. 새 테스트 `harness/antigravity-hooks/tests/nested-agent.test.mjs`는 실제 `dispatch.mjs` CLI로 작업 사본 안 워커 세션의 거부와 저장소 밖 봇 세션의 `orca … worker-start` 허용을 확인한다.
- 변이: 목록의 이름 다섯 개 각각 제거, `bunx`·`pnpx`·`yarn`·`bun` 래퍼 각각 제거, `npm x`, `@버전` 떼기, `yarn --cwd`, `yarn exec`, `bun x`, 스코프 패키지 정규식 변이 15건 모두 코퍼스가 잡았다. 새 CLI 테스트는 `agy`·`gemini`·`gemini-cli` 제거 변이를 잡았다.
- 기존 테스트 사례는 바꾸지 않았다.
- 바뀌면 다시 볼 조건: 새 에이전트 CLI 이름이 생기거나, Gemini CLI가 저장소 훅을 싣게 되거나, `watched` 판정이 본문 인자를 구분하게 되면 다시 본다.

## 알려진 빈틈

- 이름 판정이다. 다른 이름으로 복사하거나 링크한 에이전트 CLI(`~/bin/a`)는 알아보지 못한다. claude·codex도 같다.
- 인터프리터가 직접 실행하는 CLI 스크립트(`node …/@google/gemini-cli/bundle/gemini.js`)는 막지 않는다. 메인의 스크립트 파일 실행은 원래 내용을 읽지 않는다(H-35).
- `ssh host gemini`처럼 원격·미지 실행기에 넘기는 인자는 `watched` 목록으로만 본다. 그 목록에는 `claude`만 있고 agy·gemini·codex는 없다.
- `corepack yarn dlx`, `bun run`, `deno run npm:…`, `uvx`, `pipx run` 같은 실행기는 풀지 않는다.
- 저장소 밖 봇 세션은 `agy`·`gemini`를 실행할 수 있다(ADR 0217 범위). 봇이 `orca`로 띄운 워커는 그 작업 사본의 훅을 싣지만, Orca가 Gemini CLI를 워커로 띄우면 그 세션은 저장소 훅을 싣지 않는다.
