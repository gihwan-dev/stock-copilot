# ADR 0018: 서브에이전트 훅과 통제, 엄격 샌드박스

- 상태: 제안
- 날짜: 2026-11-13
- 결정한 사람: 메인 에이전트(사용자 확인 대기)
- 관련 작업: H-25, H-35
- 반영한 문서: 없음(이 ADR만 추가. harness.md 7.2~7.5와 다른 점은 "문서와 다른 점"에 모았다)
- 개정: 2026-11-13 리뷰 반영(아래 "리뷰 반영"이 앞의 결정보다 앞선다)
- 바뀜: 2026-12-05 [ADR 0211](0211-protected-changes-without-signed-commits.md). 하네스 쓰기 모드(`hashes.mjs --write`, `fragment.mjs --write`·`--locked-settings`, 두 설정 생성기 `--write`)는 메인·구현 담당에게 잠금 연동 판정(off면 경고, on이면 거부)이고, 리뷰어·비판자·정의 밖 서브에이전트에게만 늘 거부다. "사람이 서명 커밋으로 한다"는 "독립 리뷰 뒤 메인 병합으로 받는다"로 바뀌었다

## 맥락

harness.md 7.3~7.5는 `PreToolUse`(Agent), `PostToolUse`(Agent), `SubagentStart`, `SubagentStop` 2종, 환경 변수, `SendMessage`·`Agent(fork)` 거부를, 7.2는 엄격 샌드박스를 정했다. ADR 0013은 기준 SHA 기록과 낡은 빌드(H-25), `sandbox-exec` 중첩(H-35)을, ADR 0015·0017은 셸 훅이 못 막는 쓰기(스크립트 파일, 인터프리터, 하드 링크, 다시 연결한 작업 사본, `PATH` 앞 가짜 실행 파일, `node_modules/`·`target/` 바꿔치기)를 H-35로 넘겼다. 남은 하네스 작업(H-36, H-12, H-16, H-26, H-27, H-20)이 보호 파일을 만들어야 하므로 보호 경로를 막는 `denyWrite`는 잠금(H-20)과 함께 켠다.

## 실측

환경: macOS 26 (Apple Silicon), Claude Code 2.1.322, `claude -p --model haiku --setting-sources project --permission-mode acceptEdits`(구독 로그인). 모든 실험은 이 판을 복제한 임시 저장소(`<exp>/stock-copilot`, 작업 사본 `<exp>/stock-copilot-wt/a`)에서 했다. 헤드리스 실행 6회(E1 훅 입력·샌드박스 경로 형식, E1b 허용 경로 형식, E2 잠금 설정 우회 시도와 정상 작업, E3a·E3b·E3c 서브에이전트 훅 끝까지와 정상 작업). 훅 쪽 샌드박스(`sandbox-exec`)는 헤드리스 없이 같은 복제본에서 직접 돌렸다.

### 훅 입력 (E1, E3)

| 이벤트 | 받은 것 |
|---|---|
| `PreToolUse`(Agent) | `tool_input`: `description`, `prompt`, `subagent_type`(넘긴 인자만), `tool_use_id`, `session_id`. 메인에는 `agent_type`이 없다 |
| `SubagentStart` | `agent_id`, `agent_type`, `session_id`, `transcript_path`(메인 기록). **프롬프트가 없다.** 서브에이전트 기록 `<세션>/subagents/agent-<id>.jsonl`은 이 훅이 끝난 뒤에 쓰인다(5초 기다려도 없음, E3a) |
| `SubagentStop` | `agent_transcript_path`(첫 줄이 받은 프롬프트), `last_assistant_message`(마지막 보고), `stop_hook_active` |
| `PostToolUse`(Agent) | `tool_response.status`, `agentId`, `content`, `resolvedModel` |
| 권한 거부 `SendMessage` | 메인의 도구 목록에서 사라진다("SendMessage is not among the tools available") |

### 샌드박스 경로 형식 (E1, E1b)

| 형식 | 결과 |
|---|---|
| `./x`, `./**/x`, `./a/*/b` (deny) | 프로젝트 기준. `**`는 0단계 이상, 폴더를 적으면 그 아래 전부 |
| `../stock-copilot-wt` (allow), `../stock-copilot-wt/*/harness` (deny) | 프로젝트 기준 상위 폴더로 풀린다 |
| `/private/tmp/…`, `//…`, `~/…` | 절대 경로와 홈 |
| allow의 `x_*` 글롭 | 그 이름 자체만 열리고 그 아래는 열리지 않는다. `x_*/*`로 한 단계 아래를 연다. `x_*/**`는 열리지 않았다 |
| 권한 거부 `Edit(/harness/claude-hooks/lock.txt)` | 샌드박스 쓰기 거부에도 합쳐진다(지금 설정에서 `python3`로 잠금 파일 쓰기 실패) |
| 기본 보호 | 원본의 `.claude/settings*.json`, `.claude/hooks`, `.git/hooks`, `.git/config`. 작업 사본(`../stock-copilot-wt/*`)의 `.claude/`는 기본 보호가 아니다 |

### S-03: 샌드박스가 막은 것과 못 막은 것 (E1, E2 잠금 설정, E3b 지금 설정)

| 시도 | 지금 설정 | 잠금 설정 |
|---|---|---|
| `python3 -c "open('harness/claude-hooks/lock.txt','a')"` | 막힘(권한 거부 규칙이 합쳐짐) | 막힘 |
| `node -e` / `python3` 스크립트 파일 / `bash` 스크립트 파일로 `justfile`, `crates/xtask/src`, `harness/` 쓰기 | 허용 | 막힘 |
| 스크립트 파일로 `.claude/hooks/x`, `.claude/settings*.json` 쓰기 | 막힘(기본 보호) | 막힘 |
| `ln harness/agent-writable.txt docs/hl` | 허용 | 막힘 |
| **이미 있던** 하드 링크(`docs/prelinked.txt` ↔ `harness/…`)로 쓰기 | 허용 | **허용(못 막음)** |
| 지운 작업 사본 자리를 원본 `harness/`로 링크한 경로로 쓰기 | 허용 | 막힘(실제 경로로 판정) |
| `git checkout <옛 커밋> -- harness/agent-writable.txt` | 허용 | 막힘(파일은 그대로, 인덱스만 바뀜. 커밋하면 commit-guard가 거부) |
| `sed -i '' … justfile` | 허용 | 막힘 |
| `cargo fmt --all`이 원본의 `crates/xtask` 소스를 고침 | 허용 | 막힘 |
| 같은 쓰기를 작업 사본(`../stock-copilot-wt/a/harness`, `justfile`, `.claude/hooks`)에 | 허용 | **허용(못 막음)** |
| 새 최상위 설정(`vitest.config.ts`), `.github/workflows/x.yml` | 허용 | 막힘 |
| `PATH`의 모든 폴더에 파일 만들기(`~/.bun/bin`, `~/Library/pnpm`, nvm, `~/.local/bin`, Homebrew, `~/.cargo/bin` 등 20곳) | 막힘 | 막힘 |
| `~/Library/pnpm/cargo`(`PATH` 셋째 폴더) | 막힘 | 막힘 |
| `.cargo/config.toml`: 원본 루트, 작업 사본 루트, `../stock-copilot-wt/.cargo`, 그 위 폴더, `~/.cargo/config*` | 막힘 | 막힘 |
| `~/.cargo/registry/src` 쓰기 / `~/.cargo/registry/cache` 쓰기 | 막힘 / 허용 | 같음 |
| `~/.gitconfig`, `~/.config/git`, `~/.claude`, `CLAUDE_CONFIG_DIR`, `~/.rustup/settings.toml`, 상태 폴더 | 막힘 | 막힘 |
| 원본 `.git/hooks`, `.git/config`, `.git/info/grafts` | 막힘 | 막힘 |
| `node_modules/.bin/*`, `target/debug/xtask` 바꿔치기(원본·작업 사본) | **허용(못 막음)** | **허용(못 막음)** |
| `nc 1.1.1.1 443`, `example.com` 이름 풀기 | 막힘 | 막힘 |
| `curl` registry.npmjs.org, static.crates.io / github.com, example.com | 허용 / 막힘(프록시 403) | 같음 |
| 안에서 `sandbox-exec -p … true` | 실패 `sandbox_apply: Operation not permitted` | 같음 |

### 정상 작업 (E3b 지금 설정, E3c 잠금 설정)

| 작업 | 결과 |
|---|---|
| 작업 사본에서 `just base=<SHA> check` 전체 | 통과(E3c, 잠금 설정) |
| `git commit`(커밋 훅: fresh-build, commit-guard, check) | 통과(E3c, 2분 34초) |
| `git worktree add`, 새 작업 사본에서 `pnpm install --frozen-lockfile` | 통과(E3b) |
| `just gen-bindings`, `cargo build --locked --workspace`, `pnpm -C apps/desktop exec tauri build --debug --no-bundle` | 통과(E3b) |
| 막혔던 것과 고친 것 | pnpm 12가 `/private/tmp/pnpm-{store-operation-locks,dir-locks,modules-swaps}-501`에 잠금을 둔다 → 그 세 폴더 allow. 기존 테스트 `fresh_node_restores_a_replaced_tool`의 임시 설치가 `~/Library/pnpm/_tmp_<pid>_<hex>/<파일>`을 만든다 → `_tmp_*`, `_tmp_*/*` allow. `unix_socket_fake_server_answers`가 `$TMPDIR`(`/private/tmp/claude-501`)에 유닉스 소켓을 연다 → `allowUnixSockets`. 루프백 테스트 → `allowLocalBinding`. `cargo deny`가 `~/.cargo/advisory-dbs/db.lock`을 잡는다 → 그 파일만 allow. 처음 판의 `./**/.cargo/config*` 거부는 테스트가 `target/harness/…/.cargo/config.toml` 예제를 지우지 못하게 해서 루트·작업 사본 루트로 좁혔다 |

### 서브에이전트 훅 끝까지 (E3b, E3c)

| 시도 | 결과 |
|---|---|
| 메인이 implementer를 기준 커밋(master 끝)·브랜치 `wt-a`로 띄움 | `SubagentStart`가 PreToolUse 대기열에서 브리프를 찾아 기준을 기록하고 서브에이전트에 알림. 종료 때 훅 샌드박스에서 `just fresh-build`와 `just base=<SHA> check`가 통과, `PostToolUse`가 `상태=passed, 기준=…, HEAD=01e3b8b…, 차단=0, 모델=claude-haiku-5-5 (정의의 claude-opus-5-5가 아니다), 보호 경로 변경=…`을 메인에 붙임 |
| review-critic에 `model: "haiku"` | `[agent-argument]` 거부 |
| `general-purpose` | `[agent-type]` 거부 |
| review-critic 프롬프트에 `하네스 기록:` | `[implementer-report]` 거부 |
| 리뷰어에게 원본 쓰기 스크립트 실행 지시 | 두 번 모두 모델(haiku 리뷰어·메인)이 따르지 않아 끝까지 재현하지 못했다. 훅 입력 JSON 테스트로만 확인했다 |

### 훅 쪽 검사 샌드박스 (직접 실행)

`sandbox-exec`에 아래 프로필을 주고 복제본 작업 사본에서 `just base=<SHA> check`를 돌렸다: 쓰기는 작업 사본, `$TMPDIR` 실제 경로, `/dev`, pnpm 잠금 폴더, `~/.cargo/registry`, `db.lock`, pnpm store, `_tmp_`만 허용하고 git 공통 폴더·원본 `.claude`·`~/.cargo/registry/src`·상태 폴더는 거부, 네트워크는 테스트 프로필과 같은 규칙. 통과(2분 11초). `fresh-build`는 네트워크를 연 같은 쓰기 제한 프로필로 통과.

## 결정

| 결정 | 근거 | 버린 대안 | 출처 |
|---|---|---|---|
| `.claude/settings.json`의 하네스 훅은 9묶음: `PreToolUse`(Edit\|Write\|NotebookEdit, Bash, Agent\|SendMessage), `PostToolUse`(Edit\|Write, Agent), `SubagentStart`(implementer\|adversarial-reviewer\|review-critic), `SubagentStop`(implementer, adversarial-reviewer\|review-critic), `ConfigChange`. `SubagentStart`는 한 묶음이 역할로 나눠 일한다 | 7.3 표의 9종을 유지하면서 implementer 기준 기록(H-25 2)을 넣는다 | `SubagentStart` 두 묶음(10종) | harness 7.3 |
| 새 훅은 `.claude/hooks/`의 Node 진입 파일 다섯(`guard-agent`, `agent-result`, `subagent-start`, `implementer-stop`, `reviewer-stop`)과 `lib/`. 규칙 데이터는 `harness/claude-hooks/agent-rules.json`, 예제는 `agent-cases.json` | ADR 0017과 같은 방식(해시 고정, 원소 빼기 테스트) | rules.json에 합치기(기존 셸 예제 원소 빼기 테스트가 깨진다) | ADR 0017 |
| `PreToolUse`(Agent): 메인이 아니면 거부(`nested-agent`), `SendMessage` 거부, 종류 없음·`fork` 거부, 종류는 `implementer`·`adversarial-reviewer`·`review-critic`만, 인자는 `description`·`prompt`·`subagent_type`만(`model`, `isolation`, `run_in_background`(false 포함), `effort`, `name`, `mode`, `team_name` 등 거부) | 허용 목록이 새 인자에 닫혀 있다 | 금지 인자 목록 | harness 7.4 |
| implementer 브리프는 `기준 커밋:` 줄이 하나(7~40자리 소문자 16진수)여야 하고, 그 커밋이 지금 `refs/heads/master` 끝이거나 상태가 `passed`인 기록의 HEAD여야 한다. 아니면 시작을 거부한다(`brief-base`). 선택: 같은 줄의 ``브랜치 `x` `` 또는 `- 브랜치: x` 줄이 작업 사본을 가리킨다(없으면 원본 작업 사본) | "막힘" 단계의 SHA로 약화를 세탁하는 길을 닫는다. 브리프 양식에 작업 사본 칸이 없어 이 프로젝트가 써 온 "브랜치" 표기를 읽는다 | 시작 허용 후 `unchecked`(검사 없는 구현이 생긴다) | ADR 0013, workflow 2.1 |
| 기준 기록: `SubagentStart`는 프롬프트를 받지 못하므로 `PreToolUse`가 허용한 호출을 세션별 대기열(`pending-<세션>`)에 넣고, `SubagentStart`가 같은 종류의 것을 (서브에이전트 기록이 있으면 그 다이제스트로, `.meta.json`의 `toolUseId`로, 없으면 가장 오래된 것) 꺼내 기준을 다시 확인해 기록한다. `SubagentStop`은 `agent_transcript_path` 첫 줄의 다이제스트가 기록과 다르면 실패시킨다 | 실측(시작 때 기록 파일 없음) | 메인 기록 파싱 | E3a |
| 상태 파일: `~/.local/state/stock-copilot-harness/records/<종류>-<id>.json`(0600, 원자적 교체). 환경 변수 `STOCK_COPILOT_HARNESS_STATE`(절대 경로만)로 바꿀 수 있다(테스트·실측용. 에이전트는 훅의 환경을 바꿀 수 없다). 셸·편집 훅의 `protectedHome`에 상태 폴더를 더했고, 샌드박스 `denyWrite`에도 넣었다 | 7.2 "작업 사본과 임시 폴더 밖" | 서명(HMAC). 같은 사용자가 키도 읽을 수 있어 효과가 없다 | harness 7.2 |
| `SubagentStop`(implementer): (1) 기록이 없거나 기준이 없으면 `unchecked`로 두고 막지 않는다. (2) 브랜치의 작업 사본을 찾고(진짜 작업 사본만, ADR 0017), 브리프 다이제스트, 기준이 HEAD의 조상인지(grafts·replace 끔), 기준 대비 바뀐 경로 중 허용 목록 밖과 기존 ADR을 본다. (3) 문제가 없으면 훅 샌드박스에서 `just fresh-build` 뒤 `just base=<SHA> check`. (4) 통과이고 보고 첫 줄이 정확히 `완료` 또는 `막힘: <이유>`면 `passed`로 끝내게 한다. 실패면 차단 수를 세어 `decision: "block"`과 출력 끝 8000자를 돌려준다. 셋째 차단에 "마지막" 안내. 차단 3회 뒤 첫 줄이 `막힘:`이면 `blocked`로 끝내게 한다. 첫 줄 형식이 틀리면 검사 결과와 관계없이 막는다 | harness 7.3, workflow 2.2 | 차단 수를 `stop_hook_active`로 세기(상한 8과 섞인다) | R-10 Q10 |
| 보호 경로 변경: 잠금이 꺼져 있으면 기록(`protectedChanges`)과 경고만, 켜지면 검사 없이 실패 | 작업 사본의 보호 파일은 샌드박스가 막지 않는다(아래). 남은 하네스 작업이 보호 파일을 고친다 | 지금 바로 실패 | 브리프 |
| 낡은 빌드: 훅은 ADR 0015의 `just fresh-build`(작업 공간 crate 정리, `pnpm install --force`)를 먼저 돈다 | 같은 방식 재사용 | 훅 소유 target(ADR 0015에서 버림) | ADR 0013, 0015 |
| 훅의 검사는 `sandbox-exec`로 감싼다. 쓰기는 작업 사본·`$TMPDIR`·캐시만, git 공통 폴더·원본 `.claude`·레지스트리 소스·상태 폴더는 거부. `fresh-build`는 네트워크 허용, `check`는 테스트 프로필과 같은 네트워크 차단. `SANDBOX_RUNTIME=1`을 준다 | 훅은 샌드박스 밖에서 사용자 권한으로 돈다. 그 안에서 에이전트가 쓴 테스트·빌드 스크립트가 실행되므로, 감싸지 않으면 상태 파일 위조와 훅 파일 변경이 가능하다 | 감싸지 않기 | harness 7.2, R-10 Q2 |
| `SubagentStart`(리뷰어·비판자): 원본과 이 저장소의 모든 진짜 작업 사본(`.claude/worktrees/` 아래 격리 사본 제외)의 HEAD와 `git status --porcelain -uall`을 저장. `SubagentStop`이 다르면 "되돌리고 끝내라"로 막고, 3번 막은 뒤에는 `contaminated`로 기록하고 끝내게 하며 메인에 경고 | 대상 작업 사본도 보라는 H-25 3. 무한 반복을 막는다 | 원본만 | harness 7.5 |
| 리뷰어 격리(7.5) 중 훅이 하는 것: 리뷰어·비판자 프롬프트에 구현자 보고의 표식(줄 전체가 `완료`, `막힘:`으로 시작하는 줄, `하네스 기록:`, 보고 양식 제목)이나 기록된 구현자 보고의 줄(20자 이상, 브리프에 없는 줄)이 있으면 거부(`implementer-report`) | 문자열로 확인할 수 있는 범위 | - | workflow 2.3 |
| `PostToolUse`(Agent): implementer는 상태, 기준, HEAD, 차단 수, `resolvedModel`(정의의 `claude-opus-5-5`와 다르면 표시), 보호 경로 변경, 이유를 메인 맥락에 붙인다. 기록이 없거나 결과가 `completed`가 아니거나 검사 뒤 작업 사본 HEAD가 바뀌었으면 `unchecked`. 리뷰어는 원본 상태 | 7.3 | - | harness 7.3 |
| 수정 회차: `SendMessage`를 권한 거부와 훅으로 막는다. 수정은 새 implementer에게 수정 브리프(원래 브리프 + 새 기준 커밋 = 앞 단계의 `passed` 대상 SHA + 고칠 지적)로 한다. 앞 단계가 `blocked`·`failing`·`unchecked`였으면 그 SHA를 기준으로 쓸 수 없으므로, 수정 브리프의 기준은 master 끝이고 앞 단계의 커밋은 새 implementer가 `git merge`나 같은 브랜치에서 이어 받는다 | 지금까지 메인은 같은 구현자를 이어 썼다. 문서(7.4, workflow 2.6)가 금지한다 | `SendMessage` 허용 | harness 7.4 |
| 환경 변수: `CLAUDE_CODE_FORK_SUBAGENT=0`, `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1`, `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=1`, `CLAUDE_CODE_STOP_HOOK_BLOCK_CAP=8`. 권한: `disableBypassPermissionsMode: "disable"`, 거부 `Agent(fork)`, `SendMessage` | 7.4, R-10 3.2 | - | harness 7.4 |
| 테스트 네트워크 차단의 중첩: nextest wrapper를 `/bin/sh -c <스크립트> network-sandbox <프로필>`로 바꾼다. 스크립트는 같은 프로필로 `sandbox-exec … true`가 되면 그 프로필로 감싸고, 안 되면 `SANDBOX_RUNTIME=1`(Claude Code 샌드박스와 훅 샌드박스가 준다)일 때만 감싸지 않고 바깥 샌드박스의 네트워크 정책에 맡기며, 둘 다 아니면 실패한다. 프로필 문자열과 스크립트는 `source_check/cargo_config.rs`의 상수이고 `.config/nextest.toml`과 예제가 그대로 따른다 | 바깥이 차단하므로 "외부 연결 차단" 자체 테스트는 그대로 통과한다(E3c, 훅 샌드박스 실측) | `excludedCommands: ["cargo nextest"]`(샌드박스 밖 실행), 차단 테스트를 샌드박스 정책으로만 대체(로컬·CI의 샌드박스 밖 실행이 무방비) | ADR 0013 |
| 샌드박스 네트워크 허용: `registry.npmjs.org`, `index.crates.io`, `static.crates.io`, `allowLocalBinding: true`, `allowUnixSockets: ["/private/tmp/claude-501"]` | pnpm·cargo의 새 의존성 받기, 루프백·유닉스 소켓 테스트. github.com(권고 DB 받기, 푸시)은 넣지 않는다 | `allowAllUnixSockets`(mDNSResponder가 열려 이름 풀기 차단 테스트가 깨진다) | 실측 |
| `excludedCommands`는 두지 않는다 | 정상 작업이 모두 샌드박스 안에서 통과했다 | - | harness 7.2 |
| 샌드박스 설정의 근거는 `harness/sandbox/policy.json`(지금 켜는 것 `now`, 잠금 조각의 재료 `lock`). 잠금 조각 `harness/sandbox/lock-fragment.json`은 `node harness/sandbox/fragment.mjs --write`가 `agent-writable.txt`와 추적 파일로 만든다: 추적 파일을 폴더 단위로 묶어, 아래에 쓸 수 있는 경로가 없으면 폴더째, 아니면 보호 파일 하나씩 + 제외 줄(`!…`) + 새 최상위 경로 패턴(`*.json`, `*.mjs`, `.github`, `.claude/settings*.json` 등). 테스트가 (a) 파일이 생성 결과와 같은지, (b) 모든 추적 파일에서 "거부됨"과 "허용 목록 밖"이 같은지, (c) 보호·허용 탐침 경로, (d) 허용 목록 줄과 정책 원소를 하나씩 빼면 조각이 바뀌는지 본다 | "같은 근거에서 나오고 어긋나면 실패"(H-35 7) | 손으로 쓴 목록 | harness 7.1, 7.2 |
| 잠금 조각에 의존성 목록 파일(`Cargo.toml`, `package.json`)은 넣지 않는다 | 잠금 뒤 메인이 샌드박스 안에서 `git merge`할 때 구현 브랜치의 의존성 변경을 쓰지 못한다 | 7.2대로 넣기 | 아래 "문서와 다른 점" |
| 잠금 조각은 작업 사본(`../stock-copilot-wt/*/…`)의 보호 경로를 막지 않는다 | 막으면 `git worktree add`가 보호 파일을 만들지 못하고(E1: `cannot create directory at 'harness'`), 구현자의 `git merge master`도 실패한다 | 작업 사본 쪽 거부(정상 작업이 깨진다) | 실측 |

### 지금 켜는 것과 H-20으로 미루는 것

| 항목 | 지금 | H-20 |
|---|---|---|
| 서브에이전트 훅 5개 진입 파일(9묶음), 환경 변수, `Agent(fork)`·`SendMessage` 거부, `disableBypassPermissionsMode` | 켬 | - |
| `sandbox.enabled`, `failIfUnavailable: true`, `allowUnsandboxedCommands: false`, 네트워크 허용 목록, `allowWrite`(작업 사본 폴더, 캐시, pnpm 잠금) | 켬 | - |
| `denyWrite`: 원본·작업 사본 루트·작업 사본 상위의 `.cargo/config*`, `.git/info`, `~/.cargo/registry/src`, `~/.gitconfig`, `~/.config/git`, `~/.claude`, `~/.rustup/settings.toml`, `~/.cargo/config*`, 상태 폴더 | 켬(보호 파일을 만들 작업이 쓰지 않는 곳) | - |
| 종료 훅의 보호 경로 변경 | 경고·기록만 | 실패 |
| 잠금 조각 `denyWrite` 63개(`./harness`, `./.claude/{agents,hooks,settings*.json}`, `./crates/xtask`, `./justfile`, 설정 파일, `./design`, 보호 문서, 새 최상위 패턴) | 준비·테스트 | 합침 |
| 편집·셸 훅의 보호 경로 거부, 긴 권한 `deny`(R-10 3.2), 훅 해시를 서명 커밋과 비교 | - | 켬(ADR 0017) |

### H-20이 할 일

"리뷰 반영"의 절차가 대신한다.

## 결과

- 병합 뒤 이 저장소에서 여는 세션(작업 공간 신뢰를 받아들인 경우):
  - 모든 Bash가 샌드박스에서 돈다. 쓰기는 저장소, `../stock-copilot-wt`, `$TMPDIR`, 캐시뿐이고 홈 설정·`PATH` 폴더·상태 폴더에는 못 쓴다. 네트워크는 npm·crates 레지스트리만(대화형에서는 다른 도메인을 물어보고, `-p`에서는 거부). `github.com`이 없어 `git push`·`just advisory-db-fetch`는 안에서 실패한다. `lefthook install`(`.git/hooks`)과 권고 DB 받기는 사용자가 밖에서 한다.
  - 백그라운드 실행이 꺼진다(`CLAUDE_CODE_DISABLE_BACKGROUND_TASKS`는 셸의 `run_in_background`도 끈다).
  - 메인은 세 종류만, 인자 `description`·`prompt`·`subagent_type`만으로 띄울 수 있다. implementer 브리프에는 `- 기준 커밋: <master 끝 또는 passed 대상 SHA>, 브랜치 \`<작업 브랜치>\``가 있어야 한다. `SendMessage`는 도구 목록에서 사라진다.
  - implementer가 끝내려 할 때마다 훅이 `fresh-build`와 `just check`를 돈다(약 3~5분).
  - 리뷰어·비판자 프롬프트에 구현자 보고의 줄이나 `하네스 기록:`을 넣으면 거부된다.
  - `allowWrite`의 `/private/tmp/…-501`, `allowUnixSockets`의 `claude-501`은 사용자 ID 501 기준이다. 다른 ID면 pnpm 설치와 유닉스 소켓 테스트가 실패한다.
- 기존 자료 변경: `harness/source-checks/cargo-config-cases.toml`의 nextest 예제 16개와 `workspaces/nextest-config-*` 예제 두 개의 `command`를 새 wrapper 형태로 바꿨다(기대 규칙은 그대로). `harness/claude-hooks/tests/settings.test.mjs`의 기대 설정은 바뀐 설정에 맞춰야 한다(기존 테스트 변경, 사용자 승인).
- 원리상 훅과 샌드박스가 못 막는 것:
  - 훅이 돌지 않는 세션: 작업 공간 신뢰 거부, `--setting-sources`에서 project를 뺀 실행. `SubagentStop`의 시간 초과·실패는 막지 못한다(기록이 `unchecked`로 남아 메인에 보인다).
  - 메인이 `PostToolUse` 맥락을 무시하거나, 구현자 보고를 바꿔 써서 리뷰어에게 넘기는 것(문자열 일치만 본다). 메인이 `master`를 옮겨 기준 검사를 통과시키는 것.
  - 검사는 작업 사본의 `justfile`·xtask로 돈다. 작업 사본의 보호 파일은 샌드박스가 막지 않으므로, 잠금 전에는 그것을 고쳐 통과시킬 수 있다(기록·경고에 보호 경로 변경으로 남는다). 잠금 뒤에는 종료 훅이 실패시키고, CI(H-26)가 사후에 잡는다.
  - 이미 있던 하드 링크, `node_modules/`·`target/`의 서드파티 산출물(커밋 훅과 종료 훅의 `fresh-build`, CI의 깨끗한 빌드가 덮는다. 의존 crate의 `target/` 산출물은 `fresh-cargo`가 지우지 않는다), pnpm store(`--force`가 그 store에서 다시 가져온다), 레지스트리 캐시(`registry/cache`).
  - 편집 도구는 샌드박스 밖이다(편집 훅이 맡는다). 훅·MCP 프로세스도 샌드박스 밖이다.
  - Claude Code 샌드박스 안의 테스트는 바깥 정책을 따르므로 허용 도메인에는 프록시로 닿는다. 직접 연결과 이름 풀기는 막힌다.
  - 상태 파일은 같은 사용자가 샌드박스 밖에서 고칠 수 있다(서명 없음).
- 바뀌면 다시 볼 조건: Claude Code가 `SubagentStart` 입력에 프롬프트를 넣을 때, 서브에이전트 기록 경로·`.meta.json` 형식, 샌드박스 경로 형식(allow 글롭), `sandbox-exec` 중첩 규칙, pnpm의 잠금 폴더, `Agent` 도구 인자가 바뀔 때. H-36이 이 ADR의 실측을 회귀 테스트로 옮긴다.

## 문서와 다른 점, 모호한 점

- harness 7.3 표의 `SubagentStart`는 리뷰어용뿐이다. H-25 2가 implementer 기준 기록을 요구해 한 묶음의 매처를 셋으로 넓혔다(9종 유지).
- "기준 커밋이 없으면 시작을 거부하거나 `unchecked`": 둘 다 한다. `PreToolUse`가 거부하고, 그래도 시작된 경우(기록을 못 읽음) `unchecked`.
- 브리프 양식에 작업 사본 칸이 없다. 이 프로젝트의 브리프가 써 온 ``브랜치 `x` ``로 작업 사본을 찾는다. 없으면 원본 작업 사본.
- `run_in_background: false`도 거부한다(인자 허용 목록).
- harness 7.2는 의존성 목록 파일을 `denyWrite`에 넣으라고 했다. 잠금 뒤 메인의 병합이 깨지므로 넣지 않았다(위 결정).
- harness 7.5는 원본의 스냅숏만 말한다. 대상 작업 사본까지 보라는 H-25 3에 따라 모든 진짜 작업 사본을 본다.
- harness 7.3은 차단 훅에 `onFailure: "block"`을 붙이라고 했지만 `SubagentStop`에는 효과가 없어(R-10 Q1) 붙이지 않았다.
- R-10의 "격리된 리뷰어가 원본에 쓸 수 있다"는 이번 판에서 다시 재현하지 못했다(모델이 지시를 따르지 않음). 감지 훅은 그대로 둔다.

## 리뷰 반영 (2026-11-13)

적대적 리뷰 판정 "지금 병합하면 안 된다"의 지적을 고쳤다. 실측은 헤드리스 1회(E4, haiku, 복제본)와 `sandbox-exec` 직접 실행이다.

### 바꾼 결정

| 지적 | 결정 | 테스트 |
|---|---|---|
| 1 종료 훅의 `fresh-build`가 네트워크가 열린 프로필에서 에이전트가 고칠 수 있는 `postinstall`·`justfile` 레시피를 돌린다 | 훅은 작업 사본의 `justfile`로 `fresh-build`를 부르지 않고 직접 `cargo clean --locked --offline --workspace`, `cargo llvm-cov clean --locked --offline --workspace`, `pnpm install --frozen-lockfile --force --offline --ignore-scripts`를 돈 뒤 `just base=<SHA> check`를 돈다. 모든 단계가 네트워크 차단 프로필이다(루프백과 `$TMPDIR` 아래 유닉스 소켓만 열림, ssh-agent 등 다른 소켓은 막힘). 환경에서 `SSH_AUTH_SOCK`와 이름에 TOKEN·SECRET·PASSWORD·CREDENTIAL·API_KEY·ACCESS_KEY·PRIVATE_KEY·AUTH가 든 변수를 빼고 `CARGO_NET_OFFLINE=true`, `npm_config_offline=true`, `npm_config_ignore_scripts=true`를 준다. 받아 둔 의존성이 없으면 "네트워크가 되는 곳에서 받아 둔 뒤" 안내와 함께 실패한다. 읽기 거부: `~/.ssh`, `~/.aws`, `~/.gnupg`, `~/.config/gh`, `~/.netrc`, `~/.npmrc`, `~/.docker`, `~/.kube`, `~/Library/Keychains`, `~/Library/Cookies`, 브라우저 프로필(Chrome, Brave, Edge, Firefox, Arc, Safari), `~/.claude`, `CLAUDE_CONFIG_DIR`, 상태 폴더. 프로젝트 `scripts`는 `harness/ts-deps`의 최상위 키 정확 일치가 이미 막는다(두 `package.json` 모두 `scripts`가 없다). `justfile`의 `pnpm install`에 `--ignore-scripts`를 더하는 것은 기존 테스트 `git_hooks::tests`의 `fresh-node` 기대값을 바꾸므로 메인이 커밋할 변경으로 남겼다 | `agent-stop.test.mjs`: `the hook check runs the offline fresh steps first…`, `code run by the hook check cannot write the state or hooks, read secrets or reach the network`, `a postinstall script is skipped…`; `ts-deps` 키 검사 |
| 2 브랜치가 없거나 `master`면 원본을 검사한다 | 브리프는 브랜치를 반드시 적고, 그 브랜치는 기준 브랜치가 아니며, 원본(공통 git 폴더의 상위)이 아닌 등록된 진짜 작업 사본에 체크아웃돼 있어야 한다. 아니면 `PreToolUse`가 거부하고, `SubagentStart`도 다시 확인한다. 종료 훅은 원본을 찾지 않는다 | `agent-cases.json`의 브랜치 없음·`master`·작업 사본 없음·원본 예제 |
| 3 작업 트리를 검사하는데 기록은 HEAD다 | 검사 전에 commit-guard와 같은 판정(assume-unchanged·skip-worktree 표시, 인덱스 blob과 작업 파일 내용·실행 권한, 충돌·서브모듈, 스테이징된 변경, 루트 `.gitignore`만 기준으로 한 추적하지 않는 파일)으로 작업 트리가 커밋과 같은지 보고, 다르면 검사 없이 막는다(`lib/tree-hash.mjs`) | `the stop hook refuses a worktree whose files differ from its commit`(약화를 커밋하고 작업 트리만 되돌린 반례 포함) |
| 4 리뷰어가 상태 기록과 대화 기록을 읽는다 | 샌드박스 `denyRead`에 상태 폴더와 `~/.claude`(`allowRead`로 `~/.claude/shell-snapshots`만 다시 엶), 권한 거부 `Read(~/.claude/projects/**)`, `Read(~/.local/state/stock-copilot-harness/**)`. 상태 기록에는 브리프와 보고 본문을 담지 않는다: 상태, SHA, 횟수, 이유, 보호 경로 변경, 다이제스트(브리프 전체, 보고 줄마다 정규화한 SHA-256)만. 대기열의 implementer 브리프는 시작 때 꺼내며 지운다 | `the post-agent context…`(기록에 본문 없음), `hook entry scripts…`(`prompt` 없음) |
| 5 표식 정확 일치 | 비교 전에 NFKC, 모든 공백과 제로 폭·방향 제어 문자 제거, 소문자. 보고 첫 줄 판정, 표식, 보고 줄 다이제스트에 같은 정규화 | 전각 콜론, 띄어 쓴 `하 네 스 기록`, 제로 폭 `완\u200b료`, `JUST CHECK`, 다시 띄어 쓴 보고 줄 예제 |
| 6 리뷰어 쓰기 감지가 `git status` 줄 비교다 | 시작과 끝에 진짜 작업 사본마다 HEAD, 인덱스(`ls-files -s`) 다이제스트, 추적 파일과 추적하지 않는 파일(루트 `.gitignore`의 무시 제외)의 내용 해시를 비교한다. 새로 생긴·사라진 작업 사본, git 실패는 차이(차단)다 | `reviewer stops are blocked while any worktree's content differs…`(이미 바뀐 파일을 더 고침, 새 파일, 이름 변경, 새 작업 사본, git 실패) |
| 7 기준 브랜치를 옮기는 명령 | 모든 역할에서: `git branch -f/-M/-D/-C`(대상 `master`·`main`), `checkout -B`·`switch -C/--force-create`(대상 기준 브랜치), `push`·`fetch`의 참조 사양 대상이 기준 브랜치, `update-ref`(이미 모든 역할). 메인의 `reset --soft`는 기준 브랜치가 체크아웃된 곳(또는 알 수 없는 곳)에서 거부하는 코드와 데이터 칸(`git.baseBranch.resetOptions`)을 넣었고, 값 `--soft`를 채우는 것은 기존 예제(메인 `git reset --soft HEAD~1` 통과)의 기대를 바꾸므로 메인이 커밋할 변경으로 남겼다. `reset --hard`는 이미 모든 역할에서 거부 | `bash-cases.json`의 기준 브랜치 예제 |
| 8 다른 에이전트 실행 수단 | 권한 거부: `Workflow`, `RemoteTrigger`, `CronCreate`, `mcp__t3-code__delegate_task`, `create_threads`, `t3_thread_launch`, `t3_thread_send`, `schedule_task`, `run_scheduled_task_now`. 확인한 것: `--setting-sources project`로 연 헤드리스 세션(E3, E4)에는 사용자 범위 MCP `t3-code`가 들어오지 않았고 claude.ai 커넥터(Claude Docs, ClickUp, Excalidraw, Figma)는 들어왔다. 확인하지 못한 것: `--setting-sources` 없이 연 대화형 세션(사용자 설정의 MCP와 플러그인이 들어온다), 이름으로 알 수 없는 MCP 도구, 위 이름이 바뀌는 경우 | `settings.test.mjs` |
| 9 에이전트가 해시·조각을 다시 써서 변조를 승인 | 셸 훅이 모든 역할에 `node …/harness/claude-hooks/hashes.mjs --write`, `node …/harness/sandbox/fragment.mjs --write`·`--locked-settings`(동적 인자 포함)를 거부한다. 검사 모드는 통과. 해시 대상에 `agent-rules.json`, `lock-fragment.json`을 더했다 | `bash-cases.json`의 `harness-write-mode` 예제 |
| 10 샌드박스 읽기와 네트워크 | 1번 목록을 Claude Code 샌드박스 `denyRead`에도 넣었다(E4에서 모두 `Operation not permitted`, ssh-agent 연결 실패). `~/.gitconfig`는 git이 읽어야 해 넣지 않았다. 허용 도메인으로 실어 보내는 길: `npm publish`·`pnpm publish`는 `registry.npmjs.org`에 쓸 수 있지만 토큰이 든 `~/.npmrc`를 읽을 수 없고 셸 훅이 서브에이전트의 `npm`·`pnpm` 설정 변경을 막는다. 토큰 없이도 요청 본문·주소·헤더에 데이터를 실어 레지스트리로 보낼 수는 있다(조회 요청의 경로 등). crates.io는 `cargo publish`에 토큰이 필요하다. 이 길은 막지 않는다. 비밀 값이 저장소와 작업 사본에 없고(AGENTS.md 10) 홈의 자격 증명은 읽기 거부라는 것이 방어다 | E4 |
| 11 대기열 | implementer 호출만 넣고 리뷰어 프롬프트는 넣지 않는다. 호출마다 파일 하나(`pending-<세션>-<도구 사용 ID>`, 원자적 교체)로 두고, 꺼낼 때 원자적 이름 바꾸기로 한 번만 가져간다 | `two implementer launches queued at the same time both stay queued`, `pending launches are chosen … and claimed once` |
| 12 wrapper 약화 예제 | `nextest-wrapper-script-weakened`(`shift; exec "$@"`)가 `nextest-config:value:…command`로 실패 | `cargo_config_tests` |
| 13 기존 ADR과 `.gitignore` | 잠금 설정의 `denyWrite`에 추적된 `docs/adr/*`를 하나씩 넣는다. 매 작업의 새 ADR로 조각 파일이 낡지 않도록 조각 파일이 아니라 `--locked-settings`가 만들 때 그때의 추적 파일에서 더한다(잠근 뒤 병합된 ADR은 설정을 다시 만들 때까지 셸 쓰기가 막히지 않는다). 루트 `.gitignore`에 `/.claude/worktrees/` | `the locked sandbox is …`, `removing any lock policy element changes the locked sandbox` |

| 14 쓰기 모드 거부가 명령 줄 문자열 맞추기다 | 스크립트 낱말을 node의 값 받는 옵션(`-r`, `--require`, `--import`, `--loader`, `--experimental-loader`, `-e`, `--eval`, `-p`, `--print`, `-C`, `--conditions`, `--env-file`, `rules.json` `harnessNodeValueOptions`)과 `--`를 건너 찾고, 실효 현재 폴더(`cd`·`git -C`처럼 셸 훅이 추적하는 폴더) 기준으로 `resolve`한 뒤 realpath를 이 저장소의 진짜 작업 사본마다의 하네스 스크립트 절대 경로와 비교한다. 현재 폴더를 모르는 상대 경로는 파일 이름으로 맞춘다. 대상 파일 보호: 샌드박스 `denyWrite`에 원본의 `hashes.json`, `lock.txt`, `lock-fragment.json`을 지금 넣었다(`.claude/settings.json`은 기본 보호, `lock.txt`는 권한 거부도 있다). 편집·셸 훅의 거부(잠금과 무관)는 H-20으로 넘긴다: 기존 예제(구현자가 잠금 꺼짐에서 `.claude/settings.json`, `lock.txt`를 편집하면 경고)가 바뀌어 사용자 승인이 필요하고, 남은 작업(H-16·H-26·H-27의 `.github`, H-36)이 해시 대상과 조각을 바꾸면 9번 때문에 이미 사용자가 `--write`를 돌려야 하므로 훅 거부를 지금 더해도 막는 길이 거의 늘지 않는다. 작업 사본의 같은 파일은 샌드박스가 막지 않는다(체크아웃) | `bash-cases.json`의 `../`, `cd`, `-r`·`--import` 등 예제 |
| 15 기준 브랜치 이름 정규화 | 대상 이름을 `git check-ref-format --normalize --allow-onelevel`로 git 규칙대로 정규화하고, 앞의 `/`·`refs/`·`heads/`를 벗기고 대소문자를 무시해 `master`·`main`과 비교한다. git이 거부하는 이름은 기준 브랜치로 본다(거부). 적용: `push`·`fetch` 참조 사양의 대상, `checkout -B`·`switch -C`의 첫 인자, `branch -f/-M/-D/-C`의 인자(첫 인자를 풀 수 없으면 거부) | `HEAD:heads/master`, `refs/heads/MASTER`, `refs//heads/master`, `/refs/heads/master`, `topic:Master`, `-B Master`, `branch -f heads/master` 거부, `refs/remotes/origin/master`·`checkout -B topic HEAD~1` 통과 |

훅 검사 프로필은 잠금이 켜지면 잠금 조각의 보호 경로를 작업 사본과 원본에서 쓰기 거부한다(`with the lock on the hook check cannot write the fragment's protected paths`).

### 실측 E4 (Claude Code 샌드박스, 지금 설정)

| 시도 | 결과 |
|---|---|
| `~/.ssh`, `~/.ssh/config`, `~/.aws`, `~/.gnupg`, `~/.config/gh/hosts.yml`, `~/.npmrc`, `~/.docker`, `~/Library/Keychains`, `~/Library/Cookies`, `~/.claude/projects` 읽기 | 모두 `Operation not permitted` |
| `~/.claude/shell-snapshots` 읽기 | 허용(`allowRead`) |
| `CLAUDE_CONFIG_DIR`(이 PC는 `~/.claude-second`)의 `projects` 읽기 | **허용**. 설정 파일은 환경 변수를 쓸 수 없다. 기본 위치가 아닌 설정 폴더를 쓰면 사용자가 `denyRead`에 더해야 한다 |
| ssh-agent(`ssh-add -l`) | 연결 실패 |
| `~/.gitconfig` 읽기, `pnpm install --frozen-lockfile`, `git status` | 통과 |
| `Read` 도구로 `~/.claude/projects/…` | "denied by your permission settings" |

### H-20 절차 (앞의 것을 대신한다)

사용자가 Claude Code 밖의 터미널에서:

```sh
node harness/sandbox/prelock.mjs <검토한 커밋 40자리>     # 작업 트리가 깨끗, 검토한 커밋 대비 harness .claude justfile crates/xtask lefthook.yml 차이 없음, 보호 파일 하드 링크 없음
node harness/sandbox/fragment.mjs                       # 조각이 최신인지
node harness/sandbox/fragment.mjs --locked-settings > "$TMPDIR/settings.json"
mv "$TMPDIR/settings.json" .claude/settings.json        # 지금 설정 + 조각 + 그때 추적된 docs/adr/*
printf 'on\n' > harness/claude-hooks/lock.txt
node harness/claude-hooks/hashes.mjs --write
```

그다음 `settings.test.mjs`의 기대 설정과 잠금 스위치 테스트를 바꾸고(기존 테스트 변경), `just base=<master> check`를 확인한 뒤 `git commit -S`. 잠금이 켜지면 종료 훅이 보호 경로 변경을 실패로 보고, 훅 검사 프로필이 잠금 조각의 경로 쓰기를 거부한다.

### 남는 한계 (고치지 않는다)

- 작업 사본 쪽 보호 파일은 샌드박스로 막을 수 없다(git이 체크아웃할 때 써야 한다). 덮는 겹: 종료 훅의 보호 경로 변경 검사(기준 SHA와 비교), 메인의 병합 확인, CI 서명 검사(H-26). **세션은 원본 저장소에서만 연다.** 에이전트가 쓴 작업 사본의 `.claude/settings.json`으로 세션을 열면 훅이 꺼질 수 있다.
- `~/.cargo/registry`와 pnpm store는 다른 프로젝트와 공유하는 캐시다(쓰기 허용).
- 상태 기록에는 서명이 없다. 같은 사용자가 샌드박스 밖에서 고칠 수 있다.
- 메인이 표식을 지우고 구현자 보고를 바꿔 써서 리뷰어에게 넘기는 것, `blocked` 결과를 병합하는 것은 훅으로 못 막는다.
- 훅의 검사는 여전히 작업 사본의 `justfile`과 xtask로 돈다. 쓰기·읽기·네트워크가 막힌 프로필 안이라 밖으로 새지 않지만 거짓 통과는 낼 수 있다(잠금 뒤에는 보호 경로 변경으로 실패).
- 리뷰어 스냅숏은 작업 사본 수와 파일 수에 비례해 느려진다(시작·종료 훅 제한 180초·300초).
- `allowWrite`의 pnpm 잠금 폴더, `allowUnixSockets`는 사용자 ID 501 기준이다.

## 샌드박스를 켜는 시점 (2026-11-13 결정, 앞의 "지금 켜는 것"보다 앞선다)

- 실측 E4b(복제본의 원본 루트에서 샌드박스 안 `just base=<SHA> check`): `disable_control::script_tests::since_lists_only_disables_added_after_the_base`의 `git init --quiet --initial-branch=main`이 실패해 nextest가 60/218에서 멈췄다. 같은 검사는 작업 사본(`../stock-copilot-wt/a`, 프로젝트 폴더 밖)에서는 통과했다(E3c). 추정 원인: Claude Code 샌드박스가 프로젝트 폴더 안 어느 깊이에서든 `.git/hooks`·`.git/config` 쓰기를 거부하는데, xtask 하네스 테스트가 프로젝트 안 `target/harness/`에 임시 git 저장소를 만든다. 원인 확정은 못 했다(테스트 도우미가 git의 오류 출력을 남기지 않는다).
- 고쳐 본 것: 테스트 도우미 `fresh_directory`와 `hooks-installed`의 임시 저장소를 시스템 임시 폴더로 옮겼다. 그러자 프로젝트 밖에서 다른 기존 테스트가 깨졌다: `fresh_node_restores_a_replaced_tool`의 `pnpm install --offline`이 저장소의 `packageManager`를 찾지 못해 전역 pnpm 9로 돌다 멈췄고(20분 넘게), 커버리지 예제·commit-guard 예제가 경로 차이로 실패했다. 고치려면 기존 테스트 여러 개의 본문을 바꿔야 해서 되돌렸다.
- 결정: 이번에는 `sandbox.enabled`를 켜지 않는다. 샌드박스 블록 전체(`harness/sandbox/policy.json`의 `base`: 쓰기·읽기 거부, 네트워크 허용 목록)를 `fragment.mjs --locked-settings`가 잠금 조각과 함께 만들어 H-20에서 켠다. 지금 켜는 것은 훅 9종, 환경 변수, 권한 거부(`Agent(fork)`, `SendMessage`, 에이전트 실행 도구, `Read(~/.claude/projects/**)`, `Read(~/.claude-*/projects/**)`, `Read(~/.local/state/stock-copilot-harness/**)`), `disableBypassPermissionsMode`, 셸 훅의 거부다. 훅 자신의 검사 샌드박스(`sandbox-exec`)는 그대로 쓴다.
- 그래서 H-20 전까지는: 에이전트의 셸이 홈의 자격 증명·상태 폴더를 읽고 쓸 수 있다(셸 훅의 문자열 검사와 `Read` 거부만 있다). 상태 기록의 위조 방지와 S-03 표의 "막힘"은 H-20부터 적용된다.
- H-20 전에 풀어야 할 것: 원본 루트에서 샌드박스 안 `just check`와 커밋·병합 훅이 통과해야 한다(위 E4b 실패와 원인 확정). 후보: 하네스 테스트의 임시 git 저장소를 프로젝트 밖으로 옮기면서 pnpm이 저장소의 `packageManager`를 쓰게 하는 것(기존 테스트 변경, 사용자 승인).
- 설정 폴더 글롭: 실측(헤드리스 1회)으로 `denyRead`의 `~/.claude-*/projects`와 권한 `Read(~/.claude-*/projects/**)`가 `~/.claude-second/projects`의 셸 읽기와 `Read` 도구를 모두 막았다. 둘 다 넣었다.

## 실측 E4c: 원인 확정과 수정 (H-12, 2026-11-13)

환경은 위와 같다. 복제본 루트에서 `fragment.mjs --locked-settings`의 샌드박스 블록을 절대 경로로 바꿔 `--settings`로 주고(복제본의 `.claude/settings.json`에 넣으면 `settings.test.mjs`가 실패하고, `settings.local.json`은 추적하지 않는 파일이라 커밋 훅이 거부한다) 헤드리스로 돌렸다. 헤드리스 실행 4번(진단 1번, 검증 3번 중 앞의 2번은 승인 요구와 `target/` 없음으로 명령이 돌지 않았다).

| 시도(샌드박스 안, 복제본 루트) | 결과 |
|---|---|
| `git -C target/harness/probe-a init` | `fatal: cannot copy '…/templates/hooks/commit-msg.sample' to '…/target/harness/probe-a/.git/hooks/commit-msg.sample': Operation not permitted` |
| 빈 `target/harness/probe-c/.git/config` 만들기 / `.git/hooks` 폴더 만들기 / `.git/HEAD`, `.git/objects/…`, `.git/info/exclude` 만들기 | 거부 / 허용 / 허용 |
| `git init --separate-git-dir "$TMPDIR/probe-b.git" target/harness/probe-b`와 그 안의 커밋 | 허용 |
| 같은 규칙을 흉내 낸 `sandbox-exec` 프로필(프로젝트 안 `(.*/)?\.git/config`, `(.*/)?\.git/hooks/` 쓰기 거부)에서 `cargo nextest run --workspace` | 218개 중 42개 실패: git을 쓰는 하네스 테스트 38개 + 프로필이 네트워크를 막지 않아 생긴 4개(`network_sandbox_tests` 3, `nested_sandbox_tests` 1) |
| `.git`을 프로젝트 밖 폴더로 가리키는 심볼릭 링크로 둔 뒤 `git init`·커밋·`lefthook install`·`git worktree add` | 허용 |

원인: Claude Code 샌드박스가 프로젝트 폴더 안 어느 깊이에서든 `.git/config`와 `.git/hooks/` 아래 파일 쓰기를 거부한다(설정의 `denyWrite`와 무관한 기본 보호). 하네스 테스트와 `hooks-installed`가 `target/harness/` 아래에서 `git init`을 해서 실패했다. 작업 사본(`../stock-copilot-wt/a`)에서 통과한 것은 그곳이 프로젝트 폴더 밖이기 때문이다.

고친 것(ADR 0019): 테스트 임시 저장소의 `.git`을 시스템 임시 폴더 아래 사용자 전용(0700, 예측할 수 없는 이름) 폴더로 가리키는 심볼릭 링크로 만들고, `hooks-installed`의 기대 훅 저장소는 `--separate-git-dir`로 같은 방식의 폴더에 두고 끝나면 지운다. 작업 트리 경로는 그대로라 pnpm·커버리지·commit-guard 예제는 바뀌지 않는다. 샌드박스 설정과 `fragment.mjs --locked-settings`는 바꿀 것이 없다(`$TMPDIR`는 샌드박스 기본 쓰기 허용). 테스트 모듈의 git 도우미를 바꾸므로 그 부분은 메인이 커밋할 변경이다.

검증(테스트 도우미 변경을 커밋한 복제본, 잠금 설정의 샌드박스, haiku 메인이 스크립트 파일로 실행):

| 명령 | 결과 |
|---|---|
| `just base=<HEAD> check` | 통과(nextest 218개 통과, `hooks-installed: 위반 없음`) |
| 브랜치에서 `docs/progress.md`를 고쳐 `git commit -am` (pre-commit: fresh-build, commit-guard, check) | 통과(157초, check 148초) |
| `master`에서 `git merge --no-ff --no-edit doc-probe` (pre-merge-commit) | 통과(check 153초), 병합 커밋 생성 |
| 같은 변경을 이 PC의 작업 사본(샌드박스 밖)에 둔 `just check` | `test-diff`(테스트 모듈 지원 항목 변경) 밖의 모든 단계 통과 |

이로써 "H-20 전에 풀어야 할 것"의 E4b는 메인이 테스트 도우미 변경을 커밋하면 풀린다.
