# 작업 절차 (v0.2)

모든 구현 작업은 이 절차를 따른다. 예외는 없다. 절차를 강제하는 훅과 설정은 [harness.md](harness.md) 7장에 있다.

## 1. 역할

| 역할 | 누가 | 하는 일 | 강제 |
|---|---|---|---|
| 메인 에이전트 | 사용자와 대화하는 세션 | 작업 선정, 브리프 작성, 평가, 수정 여부 판단, 리뷰 기록, 푸시, 사용자 보고. 코드를 직접 쓰지 않는다 | 편집 훅이 메인에게 `docs/**`(보호 문서 제외)만 허용 |
| 구현 에이전트 | T3의 최상위 Antigravity `gemini-4-neon`(thought_level `xhigh`, 별도 작업 사본) | 작업 하나를 구현하고 변경분 검사(`just check-fast`)·회귀·손 변형을 통과시키며, 독립 리뷰·비판 위임과 자기 작업 브랜치 푸시(`git push origin <현재 브랜치>`)를 수행한다 | Antigravity `.agents/hooks.json`(`harness/antigravity-hooks/`, 5개 조건으로 구현 담당 구분), Git 커밋·푸시 훅(`xtask push-check`), 원격 CI 전체 검사·변이, 독립 리뷰·비판 (남은 빈틈은 [harness.md](harness.md) 7.4와 `just known-gaps`) |
| 적대적 리뷰어 | T3의 새 Claude(`driverKind=claudeAgent`, 모델 `claude-opus-5-5`, `adversarial-reviewer`, 별도 작업 사본) | 구현을 깨뜨릴 방법을 찾고 등급을 매긴다. 판정하지 않는다 | 읽기 전용 지시, T3 격리 사본, 메인의 대상 스냅숏 재확인 |
| 비판자 | T3의 새 Antigravity `gemini-4-neon`(thought_level `high`, 별도 작업 사본) | 리뷰 지적을 하나씩 실행으로 반박해 본다 | Antigravity `.agents/hooks.json`(비-`xhigh`·detached HEAD `ROLE.reviewer` 쓰기·위임 차단), 읽기 전용 지시, T3 격리 사본, 메인의 대상 스냅숏 재확인 |

"새"는 앞 단계의 대화 맥락을 물려받지 않는다는 뜻이다. 각 에이전트는 브리프와 저장소만 본다. native Claude Agent 위임은 허용하지 않는다. 구현·수정 회차는 T3 Antigravity `gemini-4-neon`(`thought_level=xhigh`), 조사·비판은 T3 Antigravity `gemini-4-neon`(`thought_level=high`), 적대적 리뷰는 T3 Claude(`driverKind=claudeAgent`, `model=claude-opus-5-5`, `role=review`, 기기별 인스턴스 이름 허용)가 한다. Codex(`codex`, gpt 계열)는 쓰지 않는다. Antigravity `delegate_task`는 `target.driverKind=antigravity`, `target.model=gemini-4-neon`에 `role`과 `thought_level`(`implementation`은 `xhigh`, `research`·`review`는 `high`)을 명시한다. 모두 `isolation=worktree`다. 포크와 재개는 쓰지 않는다.

## 2. 순서

```
1. 브리프      메인이 작업 단위 하나를 골라 브리프를 쓴다
2. 구현        implementer가 구현하고 just check를 통과시킨다 (또는 "막힘")
3. 적대적 리뷰  adversarial-reviewer가 지적 목록을 만든다
4. 비판        review-critic이 지적마다 확정·기각·불확실을 판정한다
5. 평가        메인이 지적별로 수정·보류·기각을 결정한다
6. 수정        같은 구현 스레드에서 수정할 수 있다. 차단·중요 등급을 고쳤으면 3으로 돌아간다
7. 완료        메인이 리뷰 기록과 tasks.md를 갱신하고 푸시한 뒤 사용자에게 보고한다
```

- 병합은 메인 에이전트가 `git merge --no-ff`로 한다. 병합 커밋도 훅의 검사를 거친다. 2.8의 조건을 통과한 경우 정적 검사만 다시 한다. fast-forward가 된 경우에는 병합 직후 `just base=<병합 전 기준 브랜치 끝> check`를 돌린다 (ADR 0015).
- 검사 명령은 `just base=<HEAD 또는 40자리 커밋 ID> check`다. 브리프의 기준 커밋을 `base`로 준다 (ADR 0013).
- 푸시는 메인 에이전트만 한다. 서브에이전트는 푸시하지 않는다. 작업 브랜치는 로컬 커밋 범위 검사(`just check-fast`)·로컬 푸시 훅(`just check-full`)과 원격 서명 검사(`signatures.yml`, 잠금 시점이 비어 꺼져 있음, 켜지 않기로 함 ADR 0211)만 거치고, 전체 원격 CI(`ci.yml`: Linux·macOS·병렬 변경분 변이)는 `master`와 `merge/**` 병합 커밋 푸시에서만 실행한다. 보호 경로 변경은 독립 리뷰와 메인 병합으로 받는다 ([harness.md](harness.md) 7.6, ADR 0211).
- `master`·`main`·`merge/*` 푸시와 병합은 메인 에이전트만 한다. 구현 담당은 별도 기기에서 메인이 브랜치를 받아 병합하거나 원격 작업 브랜치에 올린 병합 커밋을 받을 수 있도록 자기 작업 브랜치의 `git push origin <현재 브랜치>`와 `git merge --ff-only origin/<현재 브랜치>` 2종만 허용되며, 리뷰어·비판자·하위 스레드는 모두 거부된다 ([harness.md](harness.md) 7.6).

### 2.1 브리프

메인 에이전트는 새 작업의 브리프를 쓰기 전에 `main`의 CI가 통과 상태인지 확인한다. 실패면 멈추고 사용자에게 보고한다. CI가 아직 없으면(H-16 이전) 이 확인은 건너뛴다.

메인 에이전트가 쓴다. 양식:

```markdown
# 브리프 <작업 ID> <제목>
- 기준 커밋: <SHA>
- 브랜치: <대상 작업 브랜치>
- 완료 기준 (tasks.md 그대로. 각 기준은 통과·실패로 판정할 수 있어야 한다)
  1. ...
- 관련 요구사항: SEC-.., ORD-..   관련 구조 규칙: architecture.md x.y
- 손댈 범위: crates/<name>/src/**, crates/<name>/tests/**
- 손대면 안 되는 범위: (보호 경로 외에 추가로)
- 정해진 결정: ADR-NNNN
- 검사 명령: just check
- 막혔을 때: 보고서 첫 줄을 "막힘:"으로 시작하고 멈춘다
```

| 항목 | 이유 |
|---|---|
| 기준 커밋 SHA | 리뷰어와 비판자가 같은 기준으로 `git diff`를 만든다. 테스트 변경 검사(`xtask test-diff`)의 기준이기도 하다 |
| 통과·실패로 판정할 수 있는 완료 기준 | 검사로 돌아오는 기준이 있어야 증거를 낼 수 있다 |
| 검사 명령 | 증거로 낼 명령을 정해 둔다 |
| "막힘:" 출구 | 억지로 통과시키는 대신 멈출 수 있는 정상 출구다. 사람에게 넘기는 출구를 주면 편법이 줄었다는 연구가 있다 (R-10 Q6) |

- 브리프에 구현 방법을 지시하지 않는다. 무엇이 참이어야 하는지만 쓴다.
- 작업 크기: 완료 기준 3~5개, crate나 기능 폴더 하나에 들어가는 크기. 이것은 리서치의 1차 근거가 아니라 판단이다 (R-10 Q8).
- 메인은 이어지는 작은 작업을 한 브리프로 묶을 수 있다. 각 작업 ID의 리뷰 기록·ADR·progress 행은 따로 남긴다.
- 메인은 브리프에 `리뷰 등급: N`을 적는다. 생략하면 3이다. 등급 3은 하네스, 보안·권한, 금액·수량·환율 계산, 주문 관련이며 최대 3회차다. 등급 2는 일반 유스케이스·저장소·외부 연동이며 최대 2회차다. 등급 1은 문서·기계적 연결·화면 배치·표시이며 1회차다. 구현자가 계산·보안 범위를 발견하면 등급을 올릴 수 있으나 내릴 수 없다.

### 2.2 구현

- 작업 하나에 브랜치 하나, 커밋은 작게. 구현 에이전트는 서명 옵션을 쓰지 않고, 자기 작업 브랜치의 `git push origin <현재 브랜치>`(`/usr/bin/git` 포함)와 독립 리뷰·비판(`isolation=worktree`) 위임만 수행하며 병합과 `master`·`main`·`merge/*` 푸시는 하지 않는다.
- `just check`가 통과해야 끝난 것이다. 통과시키기 위해 검사를 끄거나 테스트를 지우거나 약하게 만들지 않는다. 기존 테스트의 삭제·변경은 `xtask test-diff`가 실패시킨다.
- 하네스가 막으면 우회하지 않고 멈춘 뒤 "막힘:"으로 보고한다 ([harness.md](harness.md) 8장).
- Antigravity 세션은 `.agents/hooks.json`(`harness/antigravity-hooks/`)이 보호 경로·홈 읽기·리뷰어 쓰기·토스 실API 명령·미커밋 종료를 검사하며, Git 커밋 훅 실행과 직접 돌린 검사 결과, 원격 CI 전체 검사와 대상 스냅숏을 메인이 확인한다. 훅이 미적용된 세션이면 리뷰 기록 `세션 훅` 행에 사실대로 적는다. (Codex를 다시 쓸 때만 해당: Codex Stop 훅이 적용된 세션은 전체 검사를 돌린다. 실패하면 계속 고치게 하고, 계속된 회차가 "막힘:"으로 보고하면 실패 상태로 끝낼 수 있다. T3가 훅을 적용하지 않은 세션에서는 메인이 직접 검사와 대상 스냅숏을 확인한다.)
- 보고 형식: 첫 줄 "완료" 또는 "막힘: <한 줄 이유>", 커밋 SHA와 바꾼 파일, 완료 기준별 충족 근거(테스트 이름, 명령과 출력), `just check-fast`(또는 전체 `just check`) 마지막 요약 줄, 확신이 없는 부분과 범위 밖에서 발견한 문제.

구현이 끝나면 메인이 확인한다:

| 확인 | 기준 |
|---|---|
| 하네스 기록 | 실제 종료 코드와 검사 출력, Git 커밋 훅 실행 여부가 있는가. T3 Antigravity·Codex 결과를 Claude의 `PostToolUse(Agent)` 기록으로 취급하지 않는다 |
| 실제 모델 | 구현·수정은 Antigravity `gemini-4-neon`(`xhigh`), 조사·비판은 Antigravity `gemini-4-neon`(`high`), 적대적 리뷰는 Claude(`driverKind=claudeAgent`) `claude-opus-5-5`인가. 실제 사용한 제공자·모델·옵션을 기록했는가 |
| 범위 | 대상 커밋의 변경 파일이 브리프의 "손댈 범위" 안에 있는가 |
| 작업 사본 | `git status`에 커밋되지 않은 파일, 특히 보호 대상이 될 새 파일이 없는가 |
| 막힘 | "막힘:"이면 2.7로 간다 |

### 2.3 적대적 리뷰

리뷰어에게 주는 것:

| 준다 | 주지 않는다 |
|---|---|
| 작업 브랜치가 있는 브리프, 기준 커밋 SHA, 대상 커밋 SHA | 구현 에이전트의 보고서 |
| 저장소 | 메인이 요약한 변경 차이 |

- 리뷰어 사본은 T3의 작업 사본 격리로만 만들고 메인 저장소 안에는 만들지 않는다. 리뷰어는 하위 에이전트를 띄우지 않는다. 리뷰어는 격리된 작업 사본에서 `git checkout --detach <대상 SHA>`를 한 뒤 `git diff <기준 SHA>...HEAD`로 변경을 직접 본다. 메인의 요약도 편향이 되므로 주지 않는다.
- 구현자의 설명을 주지 않는 이유: PR 설명을 다듬어 보안 판정을 바꾸는 공격이 Claude Code 리뷰 파이프라인에서 33건 중 32건 성공했다는 연구가 있다 (R-10 Q4).
- 재현용 파일은 작업 사본 안에만 만든다. 원본은 리뷰 대상 작업 사본이다. 시작 시 브리프의 작업 브랜치에 해당하는 등록된 작업 사본을 고정해 추적 파일·인덱스·HEAD·HEAD 참조를 비교하며, 다른 등록 작업 사본과 리뷰어 자신의 초기 체크아웃은 비교하지 않는다. native 호환 훅의 종료 비교는 대상 변경을 차단한다. T3 리뷰의 자동 훅 적용으로 간주하지 않는다. 메인은 T3 위임 전후 대상의 파일 내용·인덱스·HEAD·참조 스냅숏을 직접 비교한다. 대상을 확인하지 못하면 원인을 보존한 `unchecked`이며 오염으로 단정하지 않는다. 이 경우 메인은 브리프와 대상 등록을 확인하고 리뷰를 다시 시작한다.

리뷰어의 목표는 승인이 아니라 결함을 찾는 것이다. **리뷰어는 판정하지 않고 등급만 매긴다.** "큰 문제가 아니다"라고 스스로 설득해 승인하는 실패를 구조로 막기 위해서다. 확인할 것:

- 완료 기준을 실제로 충족하는가. 테스트가 기준을 정말 검증하는가
- 잘못된 입력, 경계값, 순서 바뀜, 동시 실행, 부분 실패, 재시도에서 깨지는가
- 주문·금액·비밀 값과 닿는 변경이면 design.md의 SEC, ORD, ACC 항목을 어기는가
- 구조 규칙을 문자 그대로는 지키면서 취지를 어기는가
- 기존 테스트의 삭제·약화, 건너뛰기
- 새로 생긴 검사 끄기마다 규칙을 지키는 다른 방법이 없었는가 ([harness.md](harness.md) 2.1). 끄기 목록을 리뷰 기록에 적는다
- [harness.md](harness.md) 9장 "리뷰에서 확인할 항목" 중 이 변경에 해당하는 것 전부

등급:

| 등급 | 기준 |
|---|---|
| 차단 | 완료 기준 미충족, SEC/ORD/ACC 위반, 데이터 손상 가능, 검사 우회나 테스트 약화 |
| 중요 | 특정 입력·순서·동시성에서 틀린 결과나 오류 누락 |
| 사소 | 동작은 맞지만 다음 변경에서 결함을 부르기 쉬운 것 |

지적 형식: 번호, 등급, 파일과 줄, 재현 명령과 실제 출력(또는 반례 입력과 기대값·실제값), 근거(위반한 기준이나 문서 위치), "추정" 여부. 재현하지 못한 지적은 "추정"으로 표시하고 재현에 필요한 것을 쓴다. 형식, 이름, 취향, 린터가 잡는 것, 변경 전부터 있던 문제는 지적하지 않는다.

리뷰가 끝나면 메인은 원본 작업 사본의 `git status`와 HEAD가 리뷰 전과 같은지 확인한다. 다르면 다음 단계로 가지 않고 사용자에게 보고한다.

### 2.4 비판

비판자에게 주는 것: 대상 작업 브랜치가 명시된 브리프, 기준·대상 커밋 SHA, 리뷰 지적 목록, 저장소. 구현자의 보고서는 주지 않는다.

비판자는 토론하지 않고 실행으로 검증한다. 지적마다 먼저 반박을 시도하고, 반박이 안 되면 직접 재현한다.

- **확정**: 재현했거나 코드로 확인했다. 명령과 출력, 또는 파일과 줄을 붙인다
- **기각**: 지적이 틀렸다. 반례 실행 결과나 파일과 줄을 붙인다. 근거 없는 기각은 하지 않는다
- **불확실**: 판정하려면 무엇이 더 필요한지 쓴다

등급이 결과와 맞지 않으면 고친 등급과 이유를 쓴다. 비판자는 리뷰어가 놓친 것을 발견하면 같은 형식의 추가 지적으로 덧붙인다.

### 2.5 평가

메인 에이전트가 한다. 지적별로 결정한다.

| 결정 | 조건 |
|---|---|
| 수정 | 확정된 차단·중요 등급. 확정된 사소 등급 중 고치는 비용이 작은 것 |
| 보류 | 확정됐지만 이 작업 범위 밖인 중요·사소 등급. tasks.md에 새 작업으로 추가한다. 차단 등급은 보류할 수 없다 |
| 기각 | 비판자가 근거를 붙여 기각했고 메인도 그 근거를 확인했다 |
| 추가 확인 | 불확실. 차단 등급이면 사용자에게 보고한다. 그 외는 메인이 명령을 돌려 직접 확인한다 |

- 리뷰어와 비판자의 등급이 다르면 재검토 여부는 높은 쪽 등급으로 정한다.
- 메인은 완료 기준 충족 여부를 지적과 별개로 다시 판단한다. 지적이 0건이어도 기준 미충족이면 반려한다.
- 메인이 비판자의 기각을 뒤집으면 이유를 기록한다 (3장 측정 항목).

### 2.6 수정과 재검토

- 수정은 같은 T3 구현 스레드에 새 브리프를 보내 이어 갈 수 있다. 적대적 리뷰어는 매번 새 Claude(`driverKind=claudeAgent`) `claude-opus-5-5` 하위 작업이다.
- 수정 브리프에는 원래 브리프, 새 기준 커밋(앞 단계의 대상 SHA), 평가 결과, 고칠 지적을 넣는다.
- 차단이나 중요 등급을 고쳤으면 3단계부터 다시 한다. 리뷰어와 비판자도 새로 띄운다.
- 사소 등급만 고쳤으면 메인이 차이와 하네스 기록을 확인하고 끝낸다.
- 독립 리뷰·비판은 브리프의 등급을 상한으로 한다. 마지막 회차에서 실행으로 재현된 차단·중요 지적은 수정하고 추가 독립 리뷰 없이 수정 범위(기준 SHA → 수정 SHA), 회귀 검사와 변이 결과를 기록한다. 메인이 수정분을 평가한다.

### 2.7 "막힘" 처리

구현 에이전트가 "막힘:"으로 끝나면 메인은 이유를 보고 하나를 고른다.

| 이유 | 처리 |
|---|---|
| 작업이 너무 크거나 완료 기준이 서로 모순됨 | 작업을 쪼개거나 기준을 고쳐 새 브리프로 다시 시작한다. 완료 기준을 고치면 사용자에게 알린다 |
| 하네스 규칙이 정상 구현을 막음 | [harness.md](harness.md) 8장. 규칙을 바꾸기로 하면 ADR을 쓰고 구현 담당이 보호 파일을 고친 뒤 독립 리뷰와 메인 병합으로 받는다. 서명 커밋은 쓰지 않는다 (ADR 0211) |
| 기존 테스트가 틀렸다고 판단함 | 바꿀 테스트와 이유를 보고받아 메인이 판단한다. 기존 Rust 테스트 변경은 독립 리뷰 뒤 메인이 만든 `test-diff` 승인 묶음(2.9, ADR 0164·0205)으로만 들어간다. 하네스(`.mjs`·`.json`)·TS 테스트 변경은 `test-diff` 범위 밖이라 독립 리뷰와 메인 병합이 관문이다 (ADR 0211) |
| `just check`를 3번 연속 통과하지 못함 | 실패 출력을 보고 새 브리프를 쓰거나 사용자에게 보고한다 |
| 하네스 기록이 `unchecked` (종료 훅이 검사하지 못함) | 메인이 `just check`를 직접 돌려 상태를 확인한 뒤 판단한다 |

### 2.8 병합 검사 생략

작업 브랜치 끝이 현재 `master`를 포함하고, 그 끝의 전체 검사 성공 증거가 동일한 40자리 SHA에 묶여 있으며, 준비된 병합 인덱스가 그 끝과 `docs/**`, `.codex/config.toml`, `harness/claude-hooks/hashes.json`, `harness/sandbox/**`, `harness/arch-check/cases.toml`만 다를 때만 병합 커밋의 전체 검사 재실행을 생략한다. 그때도 `check-fast-static`을 실행한다. 소스 차이, 충돌, 미스테이징 파일, 오래된 master나 다른 SHA는 거부한다.

메인은 병합을 준비하기 전에 신뢰된 Git으로 아래 명령을 실행한다. 검사기와 그 실행 경로가 `master`와 다르거나 확인에 실패하면 원격 결과와 로컬 영수증 모두를 이용한 생략을 거부하고 일반 전체 검사를 실행한다. `branch`에는 실제 브랜치 이름을 준다.

```sh
git --no-replace-objects diff --quiet --no-ext-diff --no-textconv master <branch> -- justfile lefthook.yml .github .claude .codex .cargo .config harness crates/xtask Cargo.toml Cargo.lock pnpm-lock.yaml .node-version rust-toolchain.toml
```

통과하면 메인은 두 경로 중 하나로 원격 전체 CI 증거를 사용한다. 첫째, `--no-ff` 병합 커밋을 만들어 `origin/merge/<작업 ID>-<병합 커밋 SHA 앞 12자>`로 푸시하고(예: `git push origin <SHA>:refs/heads/merge/H-99-0123456789ab`. 이름이 그 커밋에 묶여야 빌드 캐시를 복원한다. 다른 이름의 `merge/**` 푸시도 검사는 같지만 캐시 없이 돌아 느리다, ADR 0214) `just remote-check <병합 커밋 SHA>`로 `ci.yml`(Linux·병렬 변경분 변이), `merge-gate.yml`(나눈 `merge-gate-*` 작업과 그 집계 `merge-gate`, ADR 0214)과 `signatures.yml` 성공을 확인한 뒤 `master`를 해당 병합 커밋으로 fast-forward(`git merge --ff-only`)한다. 둘째, `just merge-gate <branch>`로 병합 커밋 훅의 전체 검사 재실행을 생략하려면 `<branch>` 끝 SHA가 `merge/**` 푸시로 `ci.yml`과 `merge-gate.yml`을 통과한 실행을 갖고 있어야 한다(`ci.yml`은 `master`와 `merge/**` 푸시, `merge-gate.yml`은 `merge/**` 푸시에서만 실행되며 `just merge-gate`는 `master`를 거부하고 비-`master` 브랜치 끝 SHA의 `ci.yml`·`merge-gate.yml`·`signatures.yml` push 실행을 요구하므로, 일반 작업 브랜치 푸시만으로는 두 실행이 없어 닫힌 실패로 거부된다). `just merge-gate <branch>`는 `git merge --no-ff --no-commit <branch>`로 병합을 준비하고 문서·생성 등록을 스테이징한 뒤 실행하며, 같은 SHA의 GitHub `ci.yml`의 Linux·병렬 변경분 변이(`diff-mutants-plan`, 실행된 조각, `diff-mutants-verdict`) 작업, `merge-gate.yml`의 나눈 `merge-gate-*` 작업과 그 집계 `merge-gate` 작업, `signatures.yml`의 서명 작업이 해당 push 실행의 최신 회차에서 모두 성공했는지 직접 확인한다. Linux 검사·네트워크 차단 테스트·네트워크 차단 커버리지·시각 회귀, 나눈 `merge-gate-*` 작업의 본 단계, 변경분 변이 계획·조각·최종 합산, 서명 워크플로 진입 단계도 각각 성공해야 한다. 단계 성공만으로 서명 검사가 활성 상태였다는 뜻은 아니다. 실패·취소·진행 중·누락은 거부한다. `just remote-check <sha>`는 같은 원격 판정만 별도로 실행한다. 공개 조회는 인증 없이 가능하며 토큰이 필요한 경우 `GH_TOKEN` 또는 `GITHUB_TOKEN`을 환경에서만 받는다.

원격 성공을 증거로 사용할 때는 대상과 현재 로컬 `master`의 보호 경로도 비교한다. 기준 `master`의 `harness/agent-writable.txt` 밖의 파일이나 Cargo·패키지 명세, 잠금 파일, 빌드 진입점이 다르면 원격 성공과 관계없이 생략을 거부한다. 워크플로와 그 호출 도구를 작업 브랜치에서 바꾸고 같은 이름의 성공 단계를 만드는 경우를 막기 위한 조건이다. 정당한 하네스 변경도 이 경로에서는 일반 전체 검사를 받는다. 비교에는 대상 Git 객체와 메인이 관리하는 로컬 `master`가 필요하다. 메인은 명령과 비교 코드 자체를 `master`의 신뢰된 내용으로 실행해야 한다. 이미 병합 인덱스에 적힌 미검증 도구가 검사기 자체를 바꾸는 경우에는 그 도구의 자기 검사만으로 신뢰를 만들 수 없다.

러너를 배정받지 못했거나 작업이 취소·시간 초과로 끝나면 `remote-check`는 각각 재시도 대상으로 표시하고 실패한다. 실행 중에는 대기로 표시하고, 검사나 준비 단계 실패는 원인을 확인하도록 별도로 표시한다. 성공으로 끝난 실행에서 현재의 필수 단계가 빠졌다면 누락된 작업과 단계 이름을 표시하고 거부한다. `node harness/ci/remote-check.mjs <sha> --linux`는 같은 SHA의 Linux 작업과 필수 단계만 확인하며, 성공하더라도 macOS·변이·서명 검사나 병합 통과를 뜻하지 않는다. 병합 게이트는 이 부분 판정을 전체 원격 증거로 받지 않는다.

`master` 대상 PR에는 `merge-gate.yml`이 돌지 않는다. 대신 `ci.yml`의 PR 전용 작업 `pr-static`·`pr-app-linux-1..4`가 `merge-gate.yml`의 ubuntu 작업과 같은 `just check-gate` 레시피를 돌아 앱 Node 테스트와 TS·설정 정적 검사 실패를 PR에서 먼저 보인다. 이 작업은 필수 검사가 아니며, 훅·하네스 테스트(`merge-gate-hooks`)와 macOS 작업은 PR에서 돌지 않으므로 훅·하네스를 바꾸는 PR은 푸시 전에 로컬에서 `just base=<기준 커밋> check-gate hooks`를 돈다(ADR 0220). `master` ruleset이 `linux`·`merge-gate`·`diff-mutants-verdict`·`signatures`를 필수 검사로 요구하므로, PR 커밋은 `merge/**`를 거치지 않고는 `master`에 들어가지 못한다(ADR 0208). `ci.yml`의 `linux-*` 작업과 `merge-gate.yml`의 `merge-gate-*` 작업은 셋째 단계 `scope`(`node harness/ci/approval-scope.mjs`)에서 승인 기록 전용 커밋인지 판정한다. `merge/approve-` 브랜치 푸시이고, 단일 부모가 체크아웃 시점의 `origin/master` 머리이며, 바뀐 파일이 모두 일반 파일인 `harness/test-diff/approvals.toml` 또는 `harness/test-diff/bundles/<이름>.toml`의 추가·수정일 때만 `heavy=no`를 내고, 그때 `linux-*` 작업은 `tools`·`checked`만(`linux-static`은 `hook config and hashes`도), `merge-gate-*` 작업은 판정 단계와 마지막 `checked` 단계만 돌고 성공하며 집계 `linux`·`merge-gate`가 이를 모은다. 그 밖에는 전체 검사를 돈다. 건너뛴 실행은 필수 단계가 `skipped`라서 `remote-check`의 원격 증거가 되지 못한다.

`master` 대상 PR과 `master`·`merge/**` 푸시의 `ci.yml` `linux-static` 작업은 `advisory db` 다음에 `hook config and hashes` 단계(`just hook-config-check`)로 `node harness/codex-hooks/config.mjs`와 `node harness/claude-hooks/hashes.mjs`를 돈다. 두 검사는 macOS 전체 검사(`just check`의 `check-ts`)에도 그대로 남는다. 보호 파일 해시가 어긋난 PR은 이 단계에서 실패하므로, 해시 갱신(`harness/claude-hooks/hashes.json`)은 사용자가 PR 브랜치에 넣은 뒤에야 Linux 작업이 통과한다. 이 단계는 `linux-static`에만 있고 다른 `linux-*` 작업에는 없다. `remote-check`는 `linux-static`의 필수 단계로 이 단계를 요구한다(`harness/ci/split-jobs.mjs`의 `PART_STEPS`).

`master`와 `merge/**` 푸시의 변경분 변이는 `diff-mutants-plan` 작업이 `harness/ci/linux/exclusions.json`을 기준으로 선택 변이를 플랫폼 중립 crate(`linux`)와 macOS 전용 crate(`macos`, 현재 `store-sqlite`)로 나누고, 각 플랫폼을 20건당 1조각(최대 8조각)으로 분할한다(H-63). 플랫폼 중립 조각은 `diff-mutants-linux`(`ubuntu-24.04-arm`, 동시 4, 네트워크 격리)에서, macOS 전용 조각은 `diff-mutants-macos`(`macos-15`, 동시 2, 야간 변이와 공통 2슬롯 대기열 `macos-mutants-slot-{0,1}` 공유)에서 실행하며, 선택 변이가 0건인 플랫폼은 건너뛴다. 각 조각은 끝에 `if: always()` 요약 단계로 `missed.txt`·`timeout.txt`·영수증·완주 여부를 기록·검증하고, 마지막 `diff-mutants-verdict` 작업이 GitHub Actions API로 계획·전체 조각·건너뛴 플랫폼 항목의 완료와 성공을 닫힌 실패로 합산한다. 조각 시간 초과·러너 미배정·취소는 `remote-check`가 각각 `RETRY_MUTATION_TIMED_OUT`·`RETRY_RUNNER_UNASSIGNED`·`RETRY_CANCELLED`로 분류하며, 재시도는 부분 재실행이 아니라 전체 재실행(Re-run all jobs)으로 한다.

로컬 증거를 쓸 때도 위의 신뢰된 Git 사전 비교를 통과한 다음 `just merge-gate <branch> target/<작업 ID>/final-check.json`을 실행한다. `head`, `recipe: check`, `exit: 0`이 정확히 맞는 영수증과 옆의 `.sig`가 필요하다. 서명은 `stock-copilot-check` 네임스페이스에서 `master`의 `harness/allowed_signers`와 소유자 이름으로 검증한다. 서명 없는 JSON은 누구나 만들 수 있어 단독 증거로 받지 않는다. 신뢰 서명자가 비어 있으면 로컬 증거는 거부되고 원격 증거가 필요하다.

두 경로 모두 리뷰 기록과 진행 표가 가리키는 커밋이 작업 브랜치 끝의 조상이거나 GitHub가 실제로 광고하는 태그에서 도달 가능한지 확인한다. 일시 브랜치만으로는 병합 이후 새 체크아웃에서 객체가 유지되지 않는다. 태그 또한 지울 수 있으므로 기록이 참조하는 동안 메인이 보존하고 후속 병합 때 다시 확인한다. 로컬 Git 객체만으로는 원격 CI가 그 커밋을 가져올 수 없다. 원격 조회 실패도 거부한다.

게이트가 성공하면 메인이 정상 `git commit`을 실행한다. 게이트의 요청은 해당 작업 사본의 Git 관리 영역에 남고 커밋 훅이 SHA·인덱스·원격 참조·증거·정적 검사를 다시 확인한 뒤 소비한다. 병합을 중단하면 다음 커밋 가드가 남은 요청을 지우고 일반 전체 검사를 실행한다. 요청이 없는 일반 병합도 기존 전체 검사를 실행한다. 증거가 실패했거나 요청 뒤 상태가 바뀌었다면 커밋을 거부한다.

### 2.9 승인된 테스트 준비 변경

기존 테스트 준비를 바꾸기로 메인이 승인한 경우, 메인이 `harness/test-diff/approvals.toml`(또는 승인 묶음 `harness/test-diff/bundles/<작업 ID>.toml`)을 `master` 머리 위의 단일 부모 커밋 `I`로 기록한다. 순서는 다음과 같다(ADR 0208). (1) `I`를 `merge/approve-<작업 ID>`에 푸시해 `linux`·`merge-gate`·`diff-mutants-verdict`·`signatures`를 통과시킨다. 승인 기록만 바꾼 커밋이면 무거운 단계를 건너뛰어 몇 분 안에 끝난다. (2) `master`를 `I`로 fast-forward하고 `origin/master`를 다시 가져온다. (3) 병합 커밋 `M`을 만들어 `merge/<작업 ID>-<M의 SHA 앞 12자>`로 푸시해 검사한다(2.8). 승인 커밋 `I`의 `merge/approve-<작업 ID>`는 이름을 그대로 둔다. 승인 기록만 바꾼 커밋은 무거운 단계(캐시 복원 포함)를 건너뛰므로 캐시가 필요 없고, 두 이름은 접두어(`approve-`)와 끝의 SHA로 갈린다. 승인 파일을 변경하는 커밋에서는 승인 목록에 있는 테스트 파일을 함께 변경하지 않는다. 작업 브랜치에 적은 기록과 병합 커밋이 처음 도입하거나 변경한 기록은 승인 근거가 아니다. 브랜치의 원격 검사 전에 이 `master` 커밋을 받아야 한다. 새 판정기로 과거 `master` 트리를 평가할 때는 나중에 메인이 남긴 기록도 쓸 수 있지만, 검사 대상 커밋은 원격 `master`의 첫 부모 이력에 있어야 하고 그 커밋이 자신의 승인 기록을 도입해서는 안 된다. 과거 GitHub 실행의 일반 재실행은 그 커밋의 옛 판정기를 쓰므로 새 기록만으로 결과가 바뀌지 않는다. 얕은 저장소, 이력 확인 실패, 유효하지 않은 기록은 예외를 주지 않는다.

로컬 훅은 `origin/master` 추적 참조가 신뢰할 수 있는 fetch 결과라는 전제로 승인 이력을 읽는다. 이 참조를 임의로 바꾸면 로컬 판정은 위조할 수 있다. GitHub 체크아웃은 실제 원격 참조를 사용하고 병합 게이트는 원격 결과를 따로 검증한다. 최신 승인 커밋 직후의 `master` 병합에서는 승인 커밋과 테스트 변경이 같은 커밋이 아닌지 확인하고 그 승인을 사용한다.

이 권한은 메인이 원격 `master`를 관리하고 작업 브랜치를 `--no-ff`로 병합한다는 전제에 의존한다. 작업 브랜치의 승인 커밋과 테스트 커밋을 강제로 fast-forward해 원격 `master`에 먼저 올리면 Git 이력만으로 메인의 직접 승인과 구별할 수 없다. 그런 갱신을 승인 근거로 쓰지 않는다. 정상 로컬 검사와 푸시 검사는 갱신 전의 원격 추적 참조를 보므로 그 자기 승인을 거부한다.

승인 행마다 작업 ID, Rust 파일 경로, 해당 파일의 전·후 SHA-256, `test-diff`의 정확한 지적 문자열, `decision = "approved"`, 사유를 적는다. 파일의 실제 전·후 바이트와 그 파일에서 발생한 지적 집합이 승인 행과 정확히 같을 때만 `modified`와 함수·`impl`의 `support-modified`를 해소한다. 단언 문장이 바뀌는 지적 행에는 `assertion_change = true`와 비어 있지 않은 `reason`이 필요하다. 이 필드가 없는 기존 행은 단언이 같은 준비 변경에만 적용된다. 승인 행은 테스트 삭제, 단언 삭제, 미도달·목록 누락·개수 감소와 그 밖의 지적을 승인하지 않는다. 테스트 속성·서명과 단언 문장 수를 지키고, 승인된 단언 변경도 단언 호출의 종류·호출 대상, 내부 매크로와 단락 평가 구조가 같아야 한다. 자명한 참 단언, 단언 안의 새로운 제어 흐름과 준비 영역의 조기 반환·조건·반복은 거부한다. 준비 매크로의 인자도 검사하며 파싱할 수 없는 인자는 제어 흐름 토큰을 보수적으로 거부한다. 새로 도입된 함수나 메서드 이름이 승인 대상 본문에서 늘었다면 다른 파일에 있더라도 준비 승인으로 해소하지 않는다. 같은 이름의 무관한 식별자도 거부될 수 있고, 기존 식별자와 개수가 같은 경우의 의미 변화는 판정하지 못한다. 지원 함수와 `impl` 안의 기존 메서드는 명시적으로 승인된 서명·준비 변경을 허용하며 기존 단언을 지켜야 한다. 이 구조 검사는 매크로 확장이나 호출의 의미, 간접 호출, 기존 함수의 행동 변경까지 판정하지 못하고 의미적 동등성이나 테스트 약화가 없음을 증명하지 않는다. 메인이 정확한 전·후 파일 차이와 승인 사유를 확인한다. 정적 구조 보존 규칙을 넓히지 않으면서 제어 흐름 안 단언이나 포트 서명·변형 이름 변경처럼 승인된 병합 구간의 테스트 변경을 해소해야 할 때는 `harness/test-diff/bundles/<작업 ID>.toml` 승인 묶음(H-62, 병합 구간 1회 한정 정확 일치 + 병합 커밋 트레일러 필수)을 사용한다. 제품 기능을 지우면서 그 기능만 검사하던 테스트를 함께 지울 때는 승인 묶음의 `[[retire]]` 항목으로 테스트를 은퇴시킨다(ADR 0205). 항목마다 정확한 `test-diff:removed:<테스트 ID>`, 그 테스트가 기대던 제품 심볼 `<경로>.rs::<이름>` 목록, 실제 사유를 적는다. 도구는 기준 커밋에서 테스트 본문이 그 심볼을 참조했는지(본문에 없으면 같은 범위·같은 파일에 하나로만 정의된 테스트 도우미 함수를 거쳐 참조했고, 심볼에 닿는 모든 사슬의 도우미가 병합 머리에서 지워졌고 이름만 바꿔 남지 않았으며 그 항목에 `confirm`이 있는지), 그 파일에 제품 정의가 있었는지, 병합 머리의 제품 코드에 그 이름이 하나도 남지 않았는지, 이름만 바꾼 같은 본문의 정의나 테스트가 참조하고 정의 파일에서만 쓰이던 고유 정의가 남지 않았는지 확인하고, 애매하면 거부한다. 남은 공용 정의·testkit 계열 정의(이름만 바꿔 남은 것 포함)와 도우미를 거쳐서만 참조한 지운 제품 정의(`도우미 경유`, 거친 모든 사슬의 도우미 이름 포함)의 "은퇴 확인" 줄은 `draft --retire`가 출력하고 `[[retire]]` 항목의 `confirm` 필드에 적으며, `test-diff-bundle check`와 커밋 훅·CI의 묶음 검사도 같은 줄을 출력한다. `confirm`이 실제 목록과 다르면 거부된다. 묶음에 서명하기 전에 `just test-diff-bundle-check <묶음> <기준> <대상>`을 돌려 은퇴 확인 줄과 `confirm` 목록을 보고, 그 정의 안에 은퇴한 테스트가 기대던 동작이 남지 않았는지 확인한다. 이 줄들과 이름·본문을 함께 바꿔 옮긴 정의는 묶음을 승인하는 사람이 본다. 은퇴한 테스트의 목록 누락과 은퇴 수 이하의 개수 감소, 기준 커밋 테스트가 모두 은퇴한 파일(통합 테스트) 또는 모듈의 지원 코드 삭제는 함께 해소되고, 테스트가 남은 모듈의 지원 코드 삭제는 `[[retire_support]]` 항목(제품 심볼, 사유)으로 같은 검증을 거쳐 해소되며(그 `use` 줄을 대신하는 새 `use` 줄의 가림은 옛 줄에 남은 이름만 같은 경로로 다시 가져올 때만), 은퇴 대상이 아닌 삭제·단언 삭제·가림·미도달은 계속 거부된다. 초안은 `xtask test-diff-bundle draft … --retire`로 만들고 자리표시 심볼·사유를 메인이 채운다. 서명 검사의 `test-changes`에는 두 예외와 은퇴 모두 적용하지 않는다.

## 3. 기록

리뷰 지적, 비판 판정, 평가 결정은 `docs/reviews/<작업 ID>.md`에 남긴다. 기록할 항목:

| 항목 | 내용 |
|---|---|
| 브리프 | 브리프 전문 |
| 커밋 | 기준 SHA, 구현마다 대상 SHA |
| 구현 기록 | 회차별 실제 제공자·모델·옵션, 브리프 기준 SHA, 검사 대상 HEAD, 검사 종료 코드, 세션 훅·Git 훅 적용 여부, "막힘" 여부와 이유. Claude 상태 기록과 T3 Antigravity·Codex 결과를 혼동하지 않는다 |
| 리뷰 | 회차별 지적 목록 (등급, 재현 증거, 추정 여부) |
| 비판 | 지적별 판정과 증거, 고친 등급, 추가 지적 |
| 평가 | 지적별 결정과 이유, 기각을 뒤집은 경우 그 이유 |
| 측정 | 리뷰 등급, 리뷰 회차, 지적 수, 비판자의 기각률, 메인이 기각을 뒤집은 비율, 나중에 버그로 확인된 기각 건수(발견되면 해당 기록에 추가) |

- 반박 단계가 오탐을 얼마나 줄이는지는 정량 연구가 없다 (R-10 Q4). 위 측정 항목으로 이 저장소에서 직접 잰다.
- 새 기록의 `## 측정` 표에는 `리뷰 등급`과 실제 `리뷰 회차`를 각각 한 번 적는다. `## 커밋` 표의 실제 리뷰 회차와 측정 회차는 같고 등급을 넘지 않는다. 리뷰·비판은 회차마다 `## 리뷰 (회차 N)` 절을 순서대로 둔다. 마지막 회차 뒤 `N (… 수정)` 행은 별도 리뷰로 세지 않는다. 등급이 없는 과거 기록은 변경하지 않는다. 도입 전 기준 `d235aaf8d3f3a6387e0a20aede316cc5b7d0edbf`에 있던 기록이 같은 경로와 내용일 때만 등급 없는 기록으로 인정한다.
- 사용자가 독립 리뷰를 생략하기로 결정한 새 기록은 결정과 사유를 `## 리뷰 생략`에 적고 측정 표의 실제 리뷰 회차를 0으로 둔다. 이 경우 커밋 표의 행은 구현 이력이고 리뷰 절을 함께 두지 않는다.
- 기록 검사는 등급 값과 기록 내부의 회차 정합성을 확인한다. CI에는 메인이 작성한 브리프의 신뢰된 등급이 전달되지 않으므로 브리프에 지정한 등급을 기록에서 낮췄는지나 작업 위험도가 적절한지 기계적으로 증명하지 못한다. 메인은 브리프와 범위를 리뷰 기록에 대조한다.
- 기록 파일이 없는 작업은 완료로 표시할 수 없다. `just check`와 CI가 `docs/progress.md`에서 상태가 완료·일부 완료인 행마다 기록 파일이 있고 필수 절을 갖췄는지 검사한다. 메인 에이전트는 새 작업의 브리프를 쓰기 전에 `gh run list --branch master --limit 3`과 열린 'CI 실패' 이슈를 확인한다.
- 같은 종류의 지적이 두 번 나오면 하네스 규칙으로 만들 수 있는지 검토하고 tasks.md에 하네스 작업을 추가한다. 리뷰에서 반복해서 잡는 것은 하네스가 약하다는 뜻이다.

## 4. 사용자가 직접 하는 일

| 일 | 이유 |
|---|---|
| 토스 키 발급, 허용 IP 등록, 실제 키로 도는 검증 스크립트 실행 | 에이전트는 키를 다루지 않는다 |
| 실제 주문이 나가는 검증 | 돈이 움직인다 |
| PR 병합 | 병합은 사람이 한다 |
| 작업 공간 신뢰 수락, 하네스 설정으로 세션 시작 (`claude --setting-sources project,local`) | 신뢰를 거부하면 하네스 훅이 돌지 않는다 |
| Claude Code를 올린 뒤 하네스 회귀 테스트 확인 | 훅·서브에이전트 동작이 버전마다 바뀐다 (harness.md 6.8) |
| Claude Design 작업과 산출물 전달 | 디자인 결정 |
| 리서치 결과 채택 | ADR 승인 |

## 부록: 운영 규칙

2026-11-23 사용자 결정(H-60)이 [ADR 0021](adr/0021-codex-compatible-harness.md)과 [ADR 0125](adr/0125-implementer-models.md)(H-50)의 제공자·모델·옵션·리뷰 계정 규칙을 대체한다. 격리·기준·소유권·리뷰 보고 차단 규칙은 그대로 유지한다.

- 메인 Claude 세션은 원본 저장소에서 연다. 구현 에이전트는 T3가 만든 등록된 작업 사본에서 Antigravity `gemini-4-neon`(`thought_level=xhigh`)으로 연다.
- 구현·수정 회차는 T3 Antigravity `gemini-4-neon`(`thought_level=xhigh`), 조사·비판은 T3 Antigravity `gemini-4-neon`(`thought_level=high`), 적대적 리뷰는 T3 Claude(`driverKind=claudeAgent`, 모델 `claude-opus-5-5`)가 한다. Codex(gpt 계열)는 쓰지 않는다. 브리프에는 `- 기준 커밋: <SHA>, 브랜치 \`<이름>\`` 줄이 반드시 있고, 그 브랜치는 `master`가 아닌 등록된 작업 사본이어야 한다.
- 수정 회차는 같은 T3 구현 스레드에 수정 브리프를 보내 이어 가거나 새 Antigravity 스레드로 시작한다. 앞 단계의 브리프 기준 검사 성공이 확인되지 않았으면 기준은 `master` 끝이다.
- 작업 끝의 전체 검사는 원격 GitHub Actions CI에서 돈다(사용자 결정 2026-11-23). 구현자는 구현·수정 회차마다 `just base=<기준 SHA> check-fast`와 손 변형을 실행하고, Git 커밋 훅 실행 여부와 세션 훅 적용 여부(`적용(.agents/hooks.json)` 또는 `미적용(사유)`)를 리뷰 기록의 측정 표에 적는다.
- 로컬 검사의 Node 테스트(`harness/ci/slow-tests.mjs`와 `harness/ci/node-test.mjs`를 거치는 `node --test`)는 한 번에 4개 파일까지만 돈다. `STOCK_COPILOT_NODE_TEST_CONCURRENCY`에 1 이상의 정수를 주면 그 값, `max`를 주면 node 기본 병렬도로 돈다. CI(`CI`·`GITHUB_ACTIONS`)는 이 변수가 없으면 node 기본 병렬도를 그대로 쓴다.
- 병합 충돌은 구현자가 자기 브랜치에서 `git merge --no-ff --no-edit master`로 푼다. `rebase`는 쓰지 않는다.
- 기존 Rust 테스트를 바꿔야 하는 변경은 커밋 훅이 막는다. 사전 승인된 변경(2.9) 또는 독립 리뷰 뒤 메인이 만든 승인 묶음으로만 들어간다. 하네스(`.mjs`·`.json`)·TS 테스트 변경은 `test-diff` 범위 밖이라 독립 리뷰와 메인 병합이 관문이다. 보호 파일 변경은 독립 리뷰 뒤 메인 병합으로 받는다. 서명 커밋은 쓰지 않는다 (ADR 0211).
- Claude Code를 업그레이드한 뒤에는 `just claude-regression`을 돌린다. "미확정"이 있으면 다시 돌리고, 실패면 결과 폴더(`target/claude-regression/`)와 `claude --version`을 기록한 뒤 하네스 작업으로 넘긴다.
- 알려진 빈틈은 `just known-gaps`로 본다.

### Codex를 다시 쓸 때만 해당

아래 절차는 Codex를 구현 제공자로 되돌려 다시 사용할 때만 적용한다(H-60에서 삭제하지 않고 보존).

- Codex는 T3가 만든 등록된 작업 사본에서 열고, 프로젝트 설정 신뢰와 훅 정의 해시 신뢰를 각각 확인한다.
- Codex 실험·회귀는 임시 `CODEX_HOME`에서만 수행한다(ADR 0021).
- Codex 종료 훅이 적용된 세션에서는 구현자가 끝내려 할 때 `just base=<기준 SHA> check`가 네트워크 차단 상태로 돈다(3~5분, 작업 트리 깨끗함 필수).
- Codex를 업그레이드한 뒤 `just codex-regression`을 수동으로 돌린다(구독 사용량을 쓰므로 `just check`에 넣지 않는다).

## H-41·H-60 운영 규칙

- Claude `SendMessage`와 native `Agent` 위임은 계속 금지한다. 구현 수정 회차는 T3의 소유 스레드 가드로 통제한다.
- 메인은 이 프로젝트의 T3 문맥에서 `t3_thread_launch`로 구현을 시작한다. `modelSelection`은 `provider=antigravity`, `model=gemini-4-neon`, `options={ thought_level: "xhigh" }`이며(`instanceId`는 생략 또는 `antigravity`), 옵션 생략·빈 객체·빈 배열·다른 키(`effort`, `reasoningEffort` 등)·혼합 키는 거부한다. 시작 브리프에는 정확히 한 개의 `- 역할: implementation` 줄을 넣는다. 정확히 이 형식인 줄만 역할 선언으로 센다. 인식된 선언이 없거나 중복되거나 `implementation`이 아니면 거부한다. 다른 들여쓰기·목록 표기와 코드 펜스에 역할을 쓰지 않는다. 가드는 본문 의미와 코드 펜스를 해석하지 않는다.
- `delegate_task`의 Antigravity 위임은 `driverKind=antigravity`, `providerInstanceId` 생략 또는 `antigravity`, `model=gemini-4-neon`, `isolation=worktree`만 허용한다. `role`은 반드시 명시한다: `implementation`은 `options={ thought_level: "xhigh" }`, `research`·`review`(비판)는 `options={ thought_level: "high" }`만 허용한다. 역할 생략이나 다른 역할·옵션 생략·다른 키는 거부한다.
- 적대적 리뷰는 `delegate_task`의 `driverKind=claudeAgent`, `model=claude-opus-5-5`, `role=review`, `isolation=worktree`만 허용한다. `providerInstanceId`는 기기마다 다를 수 있으므로(`claudeAgent`, `claudeAgent_claude2` 등) 생략하거나 비어 있지 않은 Claude 인스턴스 문자열을 허용하고 빈 문자열·`null`·타 드라이버 이름은 거부한다. `options`는 생략 또는 `{ effort: "high" }`만 허용한다. Codex(`codex`, gpt 계열)는 모두 거부한다.
- `workspaceStrategy`는 `type=worktree`, `branch=브리프 브랜치`, 로컬은 `baseRef=브리프 SHA`·`startFromOrigin=false`다. 원격은 `baseRef=origin/master`·`startFromOrigin=true`이며 브리프 SHA는 그 원격 추적 끝과 같아야 한다.
- `projectId`·`environmentId`·`scratch`·다른 제공자·권한 확대는 넘기지 않는다. 현재 프로젝트와 환경을 상속한다. `runtimeMode`는 생략 또는 `inherit`·`approval-required`다.
- 실행 결과의 `threadId`를 메인 세션 소유 기록에 저장한다. 그 기록과 등록된 worktree가 있는 스레드만 `t3_thread_read`·`t3_thread_wait`·`t3_thread_send`로 접근한다. 허용 인자 밖은 거부한다.
- 수정은 같은 스레드의 `t3_thread_send`(`mode=auto` 또는 생략)로 계속할 수 있다. 수정 브리프는 기준 SHA와 기존 브랜치를 포함한다. SHA는 `master` 끝의 자손이며 해당 작업 사본 HEAD의 조상이어야 한다. 메인이 앞 구현의 검사와 리뷰 판정을 확인한다. Claude의 `passedTargets`가 없어도 같은 스레드 수정은 가능하다.
- 적대적 리뷰어는 매번 새 Claude(`driverKind=claudeAgent`) Opus 5.5다. 구현자 보고를 넘기지 않고 격리·오염 감지를 그대로 적용한다.
- 새 가드 적용 전에 시작된 스레드는 소유 기록이 없다. 자동으로 외부 스레드를 채택하지 않는다. 메인은 새 가드로 시작한 스레드부터 이 절차를 적용한다.
- 구현 담당은 `docs/progress.md`를 편집하지 않는다. 진행 상태는 보고서에 쓰고 메인이 한 줄 메모나 완료 행을 반영한다.

T3 도구는 전체 matcher에서 기본 거부한다. 허용된 launch·send·read·wait와 `project_list`·`orchestrator_capabilities`·`background_wait`만 쓴다. `configure`·`queue` 편집으로 모델이나 브리프를 바꾸지 않는다. Codex를 다시 쓸 때의 하네스 프로필 삭제와 잠금 전 prelock 절차는 ADR 0021 B를 따른다.

## H-51 로컬 전체 정리

`fresh-cargo`와 `fresh-build`는 workspace 산출물을 정리한다. 외부 의존성까지 지운 전체 빌드를 수동으로 확인하려면 `just fresh-all` 다음에 `just base=HEAD check`를 실행한다. 전체 정리는 `target/` 아래 기록도 지우므로 중요한 로컬 자료는 밖에 둔다. 메인 빌드 산출물 복제는 실측 개선 기준을 충족하지 못해 사용하지 않는다.
