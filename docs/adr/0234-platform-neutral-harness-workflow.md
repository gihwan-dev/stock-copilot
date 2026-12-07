# ADR 0234: 하네스 탈플랫폼 정리와 운영·제품 규칙의 저장소 환수

- 상태: 확정
- 날짜: 2026-12-07
- 관련 작업: 항목 121 (Track A·B·C), `gihwan-dev/harness-deplatform`
- 관련 결정: ADR 0021, ADR 0205, ADR 0206, ADR 0208, ADR 0211, ADR 0214, ADR 0219, ADR 0220, ADR 0225, ADR 0226

## 맥락

그동안 저장소 문서(`docs/workflow.md`, `docs/agents/implementer.md`, `docs/harness.md`)에는 예전 T3 전용 위임 도구(`t3_thread_launch`, `mcp_t3-code_delegate_task`)와 구 모델 하드코딩이 남아 있었다. 반대로 실제 운영에서 확립된 규칙(호스트별 모델 체급 매핑, ADR 0211 구현자 역할 표시 절차, 보호·생성물 일괄 동기화 순서, `approvals.toml` 폐기 및 `merge-head` 승인 묶음 병합 열차, 주 작업 사본 fast-forward 동기화, 로컬 `CARGO_BUILD_JOBS=4`·검사 범위, UI `impeccable` 검수, 브리핑·플로팅 채팅 제품 확정 결정)은 일부가 외부 메모리에 흩어져 있어 새 호스트나 일반 터미널 환경에서 일관되게 재현하기 어려웠다.

## 결정

### Track A. 호스트 어댑터 분리 (`harness/host/model-pick.mjs`)

| 결정 | 내용 |
|---|---|
| 호스트 중립 역할 계약 | 작업 절차와 에이전트 지침에서 T3 전용 위임 하드코딩을 걷어 내고, `coordinator`(코디네이터) / `implementer`(구현자) / `reviewer`(독립 리뷰어) / `critic`(비판자) 4역할 계약으로 통일한다. 일반 터미널 단일 CLI(`git worktree add`)와 오케스트레이터(Orca·Claude·Codex)가 동일한 저장소 스크립트와 격리 규칙을 쓴다 |
| 역할별 모델 선택기 | `node harness/host/model-pick.mjs`가 환경 변수(`ORCA_*`, `ANTIGRAVITY_*`/`AGY_*`, `CLAUDE_*`/`CLAUDECODE`, `CODEX_*`), 설치된 CLI, 또는 `--host`/`--agent` 명시 인자를 읽어 표준 모델 체급을 JSON/텍스트로 출력한다 |
| 표준 모델 매핑 | `antigravity`: 코디네이터 `gemini-4-carbon-high`, 워커(구현·리뷰·비판) `gemini-4-neon-high`(`--effort high`). `claude`: 코디네이터 `fable`(`claude-fable-5-2`), 워커 `opus`(`--model opus --effort high`). `codex`: 코디네이터 `gpt-6.2-sol`, 워커 `gpt-6.2-astra`(`--model gpt-6.2-astra --effort high`) |
| 구현자 역할 표시 헬퍼 | `node harness/host/model-pick.mjs role-mark mark-implementer\|clear-role\|show-role <worktree>`가 `git -C <worktree> rev-parse --absolute-git-dir` 아래 `stock-copilot-role` 파일에 개행 없이 `implementer`를 기록·확인·제거한다(ADR 0211). 주 작업 사본, detached HEAD, `master`·`main`·`merge/*`·`review/*`·`critic/*`·`t3/*` 브랜치, `t3-*` 위임 작업 사본, 심볼릭 링크·폴더 경로에는 쓰기를 거부한다 |
| 워커 하네스 경계 | 구현·리뷰 워커 작업 사본에서는 `git push`·`gh`·타 브랜치 `git merge`를 차단(또는 금지)하고 로컬 커밋까지만 마친다. 푸시·PR 생성·통합 병합은 코디네이터가 맡는다. 호스트 메시징 CLI가 `agentArgumentSenders`(`gh`·`hub`·`orca`, ADR 0219)에 해당할 때는 본문에 파일 인자(`--body-file` 등)를 쓰고 제목에 감시 명령 이름을 넣지 않는다 |

### Track B. 보호·생성물 일괄 동기화 및 통합 병합 열차 스크립트 (`harness/workflow/`)

| 도구 | 내용 |
|---|---|
| `harness/workflow/sync-protected.mjs` | `--check`(기본) / `--write`로 보호·생성물을 고정 순서대로 검증·동기화한다: (1) `.codex/config.toml` 외 Codex 설정(`harness/codex-hooks/config.mjs`), (2) `.agents/hooks.json`(`harness/antigravity-hooks/config.mjs`), (3) `harness/sandbox/lock-fragment.json`(`harness/sandbox/fragment.mjs`), (4) `harness/known-gaps/list.mjs` 실측 요약 줄과 `docs/adr/0021-codex-compatible-harness.md`의 `known-gaps:` 줄 일치 확인·자동 갱신, (5) `justfile`과 `harness/check-list/justfile.json` 일치 검증, (6) `harness/ci/workflow-policy/check.mjs` 검증, (7) 마지막에 `harness/claude-hooks/hashes.mjs` 재계산·검증 |
| `harness/workflow/merge-train.mjs` | `branch-name <ID> [SHA\|REF]`로 캐시 복원 조건(ADR 0214, `harness/ci/build-cache.mjs`)을 만족하는 `merge/<ID>-<M SHA 앞 12자>` 브랜치와 푸시 명령을 계산·검증한다. `preflight`로 기존 Rust 테스트 변경 시 `approvals.toml` 경로 폐기를 명시하고 `--mode merge-head` 승인 묶음(`draft` → `check` → `merge/approve-<ID>` 단일 부모 커밋 `I` → `master` fast-forward → `I` 위 `T` `--no-ff` 병합과 `Test-Diff-Bundle`·`Test-Diff-Findings` 트레일러 부착 → 로컬 `xtask test-diff <I>` 사전 검증)과 `master-protect` 필수 체크 4종(`linux`, `merge-gate`, `diff-mutants-verdict`, `signatures`) 절차를 출력한다. `sync-main-checkout [--check\|--apply]`로 병합 직후 주 작업 사본(`git worktree list` 첫 항목)이 `origin/master`보다 뒤처졌는지 확인하고 안전 조건(클린 `master`, `ahead == 0`)에서만 `--ff-only`로 맞춘다 |
| 비-CI 기본 빌드 병렬도 | `harness/workflow/local-env.mjs`가 비-CI 환경에서 `CARGO_BUILD_JOBS=4` 기본값을 적용·안내한다(`justfile` 1줄 기본값 추가는 CI 2차 PR(ADR 0233)과 충돌을 피하기 위해 분리한다) |

### Track C. 로컬 자원·검사 범위 · UI 검수 · 제품 결정의 저장소 환수

| 항목 | 반영 위치 | 내용 |
|---|---|---|
| 로컬 자원 한도와 검사 범위 | `docs/workflow.md`, `docs/agents/implementer.md` | 비-CI 로컬 동시 한도는 `Rust 빌드 워커 1개 + 프런트 워커 1개`, `CARGO_BUILD_JOBS=4`다. 푸시 전 로컬에서 `just check-fast` 등 전체 스위트 실행을 금지하고, 바꾼 크레이트·패키지 관련 테스트, `harness/ci/macos-app-tests.json`·`harness/ci/screen-audit-tests.json` 중 바꾼 화면 관련 파일, 빠른 정적·포맷·`sync-protected.mjs --check`만 로컬에서 돌린다. 전체 스위트는 PR CI와 `merge-gate`에 위임한다 |
| UI `impeccable` 검수 | `docs/agents/implementer.md`, `docs/harness.md` 9장(`RV-19`) | 화면·컴포넌트·레이아웃·문구 등 UI 변경의 구현과 독립 리뷰에서는 `impeccable` `critique` + `audit`(디자인 위계·접근성·오버플로·최소 창 `960×640`)을 필수 점검하고 **P0·P1 0건**을 확인한다 |
| 제품 도메인 결정 2건 | `docs/open-issues.md` 0장 | (a) 모든 브리핑(아침 브리핑·장 마감 리뷰·미국장 전 점검)은 스키마 검증된 구조화(결정적) 응답으로 받고 UI는 종목별 아코디언(기본 접힘, 접힌 상태에서 경고·주의 등 중요도 표시, ADR 0206)으로 둔다. (b) 채팅은 별도 탭이 아니라 우측 하단 플로팅 액션 버튼(열면 가장자리 폭 조절·접기 지원 시트, ADR 0225·0226·`chat-floating-action-decisions.md`)으로 두고 텍스트 드래그 앤 드롭과 화면 영역 우클릭으로 대시보드·브리핑에서 바로 질문을 시작한다 |

## 검증

- `harness/ci/tests/host-model-pick.test.mjs`: 모델 매트릭스, 환경·CLI 자동 감지, `role-mark mark-implementer`/`clear-role`/`show-role` 및 주 작업 사본·보호 브랜치·detached HEAD·`t3-*`·심볼릭 링크 거부 검증.
- `harness/ci/tests/workflow-sync-protected.test.mjs`: `localBuildEnv`(`CARGO_BUILD_JOBS=4`), `known-gaps` ADR 불일치 감지·자동 갱신·닫힌 실패, 7단계 실행 순서(`claude-hooks-hashes` 최종 실행) 검증.
- `harness/ci/tests/workflow-merge-train.test.mjs`: `merge/<ID>-<SHA12>` 계산과 `build-cache.mjs` 규칙 일치, `approvals.toml` 폐기 및 `--mode merge-head` 프리플라이트 출력, `sync-main-checkout` 뒤처짐 감지·`--apply` fast-forward 및 더티/비-`master` 거부 검증.
- 모든 새 테스트는 기존 `just check` Node 테스트 러너 글롭(`harness/ci/tests/*.test.mjs`)에 포함되며 `check-list.test.mjs`로 확인한다.

## 남는 한계

- `justfile`에 비-CI 기본 `CARGO_BUILD_JOBS=4` 1줄을 추가하는 변경은 CI 2차 PR(ADR 0233)과의 파일 충돌을 피하기 위해 본 ADR 범위에서 제외했으며, 그전까지는 `harness/workflow/*` 스크립트와 문서 안내로 적용한다.
- 기존 `.claude/hooks/` 및 `harness/antigravity-hooks/` 안의 레거시 T3 위임 규칙 코드는 기존 회귀 테스트와의 호환을 위해 즉시 삭제하지 않고 유지하며, 후속 정리 작업에서 호스트 어댑터 계층으로 완전히 이관한다.
