# ADR 0210: 보호 파일·기존 테스트 변경을 서명 커밋 없이 독립 리뷰와 메인 병합으로 받는다

- 상태: 확정 (2026-12-05)
- 날짜: 2026-12-05
- 결정한 사람: 사용자(주인 결정 2026-12-05)
- 관련 작업: 하네스 `harness/relax-protected`
- 대체하는 서술: ADR 0003(사람 승인은 서명 커밋, 기존 테스트는 사용자 서명 커밋만 통과), ADR 0017·0018(하네스 쓰기 모드는 사람이 서명 커밋으로), ADR 0020(서명 검사 잠금 절차), `AGENTS.md` 5항, `docs/harness.md` 7.1·7.6·8장, `docs/workflow.md` 2장 막힘 표·4장·부록
- 반영한 문서: `AGENTS.md`, `docs/harness.md`, `docs/workflow.md`, `docs/agents/implementer.md`, `docs/tasks.md`, `.claude/hooks/lib/bash-guard.mjs`, `harness/claude-hooks/rules.json`, `harness/antigravity-hooks/adapter.mjs`, `harness/antigravity-hooks/dispatch.mjs`

## 맥락

ADR 0003은 보호 파일 변경과 기존 테스트 변경의 승인 표시를 사용자의 SSH 서명 커밋(Secure Enclave, Touch ID)으로 정했다. 그러나 서명 검사의 잠금 시점(`harness/ci/signatures/lock-point.txt`)과 허용 서명자 목록(`harness/allowed_signers`)은 지금까지 한 번도 채워지지 않았다. 실제로는 메인이 리뷰 기록과 승인 묶음을 보고 병합해 왔고, 문서의 "사용자 서명 커밋으로만"은 지켜지지 않는 규칙으로 남았다. 그사이 세션 훅은 `hashes.mjs --write` 같은 하네스 쓰기 모드를 "사람이 서명 커밋으로 한다"며 모든 역할에 막았다. 그래서 새 ADR 하나만 더해도 해시·Codex 설정을 다시 만들 수 없어 작업이 멈췄다(fin-a, h-67, A-13, D-45 등의 리뷰 기록).

Antigravity 훅에도 두 문제가 있었다. 첫째, 한 세션에 작업 공간이 여러 개 열려 있으면 Antigravity는 첫 작업 공간(예: Orca `pomfret`)에서 훅을 실행한다. 훅은 프로세스 cwd로 세션 작업 사본을 정했고, 도구의 실제 작업 폴더(예: Orca `stonefish`)는 그 밖으로 판정되었다. 그 결과 `read_file`·`run_command`까지 모든 도구가 `[antigravity-input] 도구 작업 폴더가 세션 작업 사본 밖이다`로 막혔다. 둘째, 구현자 역할은 모델 이름이 정확히 `gemini-4-neon-xhigh`일 때만 주어져, `high`로 뜬 Orca 워커는 리뷰어로 닫혀 쓰기를 하지 못했다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 커밋 서명은 켜지 않는다. `signatures.yml`, `harness/ci/signatures/`, `lock-point.txt`(빈 파일), `harness/allowed_signers`(빈 목록)는 지우지 않고 꺼진 채로 둔다(주인 결정 2026-12-05) | 사람 서명 대기는 작업을 멈추게 할 뿐 실제로 쓰인 적이 없다. 장치를 남겨 두면 나중에 켜는 결정을 ADR 하나로 할 수 있다 | 장치 삭제(되살릴 때 검증을 다시 만들어야 한다), 서명 켜기 |
| 보호 파일(harness.md 7.1) 변경은 독립 리뷰(적대적 리뷰·비판)를 거친 뒤 메인 봇(stock copilot, 주인 위임)이 커밋·병합으로 받는다. 사용자 서명 커밋을 요구하지 않는다 | 실제 운영과 문서를 맞춘다. 내용 승인의 증거는 리뷰 기록과 메인 평가다 | 사람 서명 유지 |
| 기존 테스트 변경은 지금처럼 `test-diff` 승인 행(`approvals.toml`)·승인 묶음(`harness/test-diff/bundles/`, ADR 0164·0205)으로만 들어간다. 묶음은 메인이 독립 리뷰 뒤 만든다 | 테스트 약화를 막는 기계 검사는 그대로 둔다. 바뀌는 것은 "사용자 서명"이라는 승인 표시뿐이다 | 승인 묶음 없이 리뷰만으로 통과 |
| 기계 검사(`test-diff`, 승인 묶음 검사, 워크플로 정책, 보호 파일 해시·Codex·Antigravity 설정 일치 검사, 리뷰 기록 검사, `merge-gate`)는 바꾸지 않는다 | 서명은 승인 표시였을 뿐, 약화 탐지는 이 검사들이 한다 | - |
| 셸 훅의 하네스 쓰기 모드(`harness/claude-hooks/hashes.mjs`, `harness/sandbox/fragment.mjs`, `harness/codex-hooks/config.mjs`, `harness/antigravity-hooks/config.mjs`의 `--write`·`--locked-settings`)는 메인·구현 담당(Claude·Codex·Antigravity 최상위 세션)에게 보호 경로 편집과 같은 잠금 연동 판정을 준다. `lock.txt`가 `off`이면 경고만 하고, `on`이면 거부한다. 리뷰어·비판자·정의 밖 서브에이전트는 잠금과 관계없이 거부한다 | 생성물은 손으로 고치지 않고 정해진 스크립트로만 만든다. 그 일을 하는 세션이 막히면 안 된다. 리뷰 역할의 쓰기 금지는 유지한다 | 모든 역할 허용, 쓰기 모드 판정 삭제 |
| 두 설정 생성기(`codex-hooks/config.mjs`, `antigravity-hooks/config.mjs`)를 `rules.json` `harnessScripts`에 더한다. Antigravity 어댑터의 정적 쓰기 모드 예외(`isStaticPrelockGenerator`)는 공통 판정이 같은 일을 하므로 지운다 | 지금까지는 리뷰어 모델의 Antigravity 세션도 잠금이 꺼져 있으면 설정 생성기를 돌릴 수 있었다(잠금 `on`에서만 거부) | 어댑터별 예외 유지 |
| 보호 경로 편집 판정(`protected-path`)은 지금처럼 잠금이 꺼져 있으면 경고만 한다. H-20 로컬 잠금은 켜지 않는다. 켜려면 `protected-path`를 경고로 바꾸는 후속 변경과 새 ADR이 먼저 필요하다 | `lock.txt`는 하나의 스위치로 보호 경로 거부와 하네스 쓰기 모드 거부를 함께 켠다. 이번 결정에서 둘 다 막지 않으므로 스위치를 켜지 않는다. 판정 자체는 그대로 두어 `bash-cases.json`·`edit-cases.json`의 잠금 `on` 사례 110건을 바꾸지 않는다 | 잠금 `on`에서도 `protected-path`를 경고로 바꾸기(이번 범위 밖) |
| 위험 명령 차단은 그대로 둔다: `--no-verify`, 강제 푸시, `git config`·`git -c`, 훅·git 환경 변수, 이력 조작, 비밀·홈 설정 읽기, 리뷰어·비판자의 편집·셸 쓰기, 토스 실API 명령, 서브에이전트의 임의 푸시 | 서명과 무관한 안전 장치다 | - |
| Antigravity 훅은 훅 입력의 `cwd`(호스트가 주는 값, 모델이 고르는 도구 인자가 아니다)가 같은 저장소에 등록된 작업 사본 안이면 그 작업 사본을 세션 작업 사본으로 삼는다. 등록되지 않은 폴더, 상대 경로, 없는 경로이면 지금처럼 훅 프로세스 cwd의 작업 사본을 쓴다 | 여러 작업 공간이 열린 세션에서 첫 작업 공간의 훅이 다른 Orca 작업 사본의 도구 호출을 판정한다. 세션 작업 사본 밖 쓰기 거부(`worktree-scope`)는 새 세션 작업 사본 기준으로 계속 적용된다 | 작업 공간마다 훅을 따로 돌게 하기(Antigravity 동작이라 저장소에서 바꿀 수 없다), 작업 사본 검사 끄기 |
| Antigravity 구현자 모델은 `gemini-4-neon-high`·`gemini-4-neon-xhigh`(대소문자·앞뒤 공백 무시)다. 다른 조건(분리 작업 사본, 비-`master`/`main`/`merge/*`/`review/*`/`critic/*`/`t3/*` 브랜치, 비-`t3-*` 작업 사본, 비-위임 스레드)은 그대로다 | Orca 워커는 `high`로 뜬다. `medium` 이하와 모르는 이름은 리뷰어로 닫힌다 | `xhigh`만 인정 |

## 결과

- `AGENTS.md` 5항, `docs/harness.md` 7.1·7.2·7.4·7.6·7.7·8장, `docs/workflow.md`, `docs/agents/implementer.md`, `docs/tasks.md`의 "사용자 서명 커밋으로만" 서술을 새 규칙으로 바꿨다. 이미 쓴 ADR과 리뷰 기록의 서명 서술은 당시 기록으로 두고, ADR 0003·0017·0018·0020 머리에 이 ADR로 바뀌었다는 줄을 더했다.
- 바뀐 기존 테스트(이 병합 구간의 승인 묶음에 넣는다): `harness/claude-hooks/bash-cases.json`(메인·구현 담당의 쓰기 모드 사례 22건을 `deny`에서 `warn`으로), `harness/antigravity-hooks/tests/adapter.test.mjs`·`dispatch.test.mjs`·`parity.test.mjs`(리뷰어 모델을 뜻하던 `gemini-4-neon-high`를 `gemini-4-neon-medium`으로, 동등성 테스트의 쓰기 모드 예외 분기 삭제).
- 새 테스트: `harness/antigravity-hooks/tests/orca-workspace.test.mjs`, `harness/codex-hooks/tests/protected-relax.test.mjs`, `bash-cases.json`의 새 사례(리뷰어 거부, 잠금 `on` 거부, 두 설정 생성기).

## 알려진 빈틈

- `lock.txt`를 `on`으로 바꾸면 보호 경로 편집과 하네스 쓰기 모드가 다시 모든 세션에서 거부된다. 잠금은 하나의 스위치로 샌드박스 잠금 설정과 보호 경로 거부를 함께 켠다. 샌드박스만 켜려면 `protected-path`와 `harness-write-mode`의 잠금 연동을 먼저 풀어야 한다.
- Antigravity 세션의 도구 작업 폴더가 저장소 밖(다른 프로젝트 폴더)이면 이 저장소의 훅이 그 호출을 계속 거부한다. 한 Antigravity 세션에 이 저장소와 다른 프로젝트 작업 공간을 함께 열지 않는다.
- Antigravity 역할 판정은 모델 이름으로 구현자와 리뷰어를 나눈다. `high`로 뜬 비판자 세션이 위임 스레드·`review/*`·`critic/*` 브랜치·`t3-*` 작업 사본 밖에서 열리면 구현자 권한을 받는다. 비판자는 위임(`isolation=worktree`)으로만 띄운다.
