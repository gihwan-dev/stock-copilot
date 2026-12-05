# Stock Copilot 저장소 지침

토스증권 계좌를 연결해 구독 AI가 종목별 확률을 추정하면, 앱의 코드가 그 확률로 매수·매도 신호를 띄우고 사람이 승인하는 개인용 macOS 데스크톱 앱이다.

## 먼저 읽을 문서

| 문서 | 내용 |
|---|---|
| [docs/open-issues.md](docs/open-issues.md) | 사용자가 확정한 결정과 실측 항목. 다른 문서와 부딪히면 이것이 앞선다 |
| [docs/design.md](docs/design.md) | 제품 설계와 비기능 요구사항 (SEC, ORD, ACC, PERF, API, REL, AI, UX, MNT) |
| [docs/architecture.md](docs/architecture.md) | 시스템·코드 구조, 의존 규칙, 주문 안전 구조 |
| [docs/harness.md](docs/harness.md) | 강제 규칙과 보호 파일 |
| [docs/workflow.md](docs/workflow.md) | 구현 → 적대적 리뷰 → 비판 → 평가 → 수정 절차 |
| [docs/tasks.md](docs/tasks.md) | 작업 단위 |
| [docs/adr/](docs/adr/) | 확정한 결정과 버린 대안 |
| [docs/research.md](docs/research.md) | 리서치 목록과 프롬프트 |

## 반드시 지킬 것

1. 2026-11-25부터(사용자 결정, ADR 0173) 구현·수정·리뷰는 모두 T3 Claude Opus 5.5(effort medium)가 한다. Antigravity·Codex는 쓰지 않는다. 묶음 스레드는 [docs/agents/bundle-rules.md](docs/agents/bundle-rules.md)를 따른다. 아래 2항의 리뷰 등급·회차는 ADR 0173이 대체한다.
2. 구현이 끝나면 새 Claude(`driverKind=claudeAgent`) Opus 5.5의 적대적 리뷰(`adversarial-reviewer`)와 새 Antigravity `gemini-4-neon`(`high`)의 비판을 거친다. 메인은 브리프에 `리뷰 등급: N`을 적는다. 등급 3은 하네스, 보안·권한, 금액·수량·환율 계산, 주문 관련이며 최대 3회차다. 등급 2는 일반 유스케이스, 저장소, 외부 연동이며 최대 2회차다. 등급 1은 문서, 기계적 연결, 화면 배치·표시이며 1회차다. 구현자는 계산·보안 범위를 발견하면 등급을 올릴 수 있으나 내릴 수 없다. 마지막 회차에서 실행으로 재현한 차단·중요 지적은 고친 뒤 추가 독립 리뷰 없이 수정 범위와 회귀·변이 결과를 기록하고 메인이 평가한다. 메인 Claude는 오케스트레이션·평가와 `docs/**` 편집을 한다. 리뷰어와 비판자에게 구현자의 보고서를 주지 않는다.
3. 구현자 보고의 첫 줄은 "완료" 또는 "막힘: <한 줄 이유>"다.
4. 작업 중에는 `cargo nextest run -p <crate>`와 `just base=<기준 SHA> check-fast`를 쓴다. 작업 브랜치 커밋은 변경분 검사, `master` 직접 커밋과 CI는 전체 `just check`를 쓴다. 메인의 `--no-ff` 병합 커밋은 전체 검사가 원칙이며 [workflow.md](docs/workflow.md)의 `merge-gate` 조건이 모두 통과하면 정적 검사만 다시 한다. 검사를 끄거나 테스트를 약하게 만들어 통과시키지 않는다.
5. 보호 파일(docs/harness.md 7.1)과 기존 테스트는 작업에 필요할 때만 바꾸고, 바꾼 파일과 이유를 보고에 적는다. 이런 변경은 독립 리뷰를 거친 뒤 메인 봇(stock copilot, 주인 위임)이 커밋·병합으로 받는다. 기존 Rust 테스트 변경은 `test-diff` 승인 묶음(`harness/test-diff/bundles/`, ADR 0164·0205)으로만 들어간다. `test-diff`는 `.rs`만 보므로 하네스(`.mjs`·`.json`)·TS 테스트 변경은 독립 리뷰와 메인 병합이 관문이다. 커밋 서명은 쓰지 않는다(ADR 0211).
6. 주석을 쓰지 않는다. 검사 끄기는 규칙을 지킬 방법이 없을 때만, 한 줄·규칙 하나·이유를 적는 형태로만 쓴다(docs/harness.md 2.1). 끈 곳은 보고에 적는다.
7. AI는 확률과 근거만 낸다. 임계값 비교, 방향, 수량, 가격은 코드(Rust `domain`)가 정한다. 금액, 비중, 확률 계산도 `domain`에서만 한다. TypeScript는 표시만 한다.
8. 사람 승인 없이 주문이 나가는 경로를 만들지 않는다. AI와 MCP 쪽 코드는 주문 전송 포트에 닿지 않는다.
9. 단순함 원칙(docs/open-issues.md 0장 P-1~P-10)을 지킨다. 사용자 절차와 설정을 늘리지 않고, 내부 장치의 이름과 상태를 화면에 드러내지 않는다.
10. 토스 키와 실제 계좌 데이터를 다루지 않는다. 실제 키가 필요한 일은 사용자가 한다.
11. 구조에 영향을 주는 선택은 `docs/adr/`에 기록한다.
12. 원시 타입을 그대로 쓰지 않는다. Rust는 newtype, TypeScript는 브랜드 타입만 쓴다. 불린도 쓰지 않고 열거형(TS는 리터럴 유니온)으로 쓴다. 화면 문구는 `messages.ts`에만 둔다. `string`, `number`, `boolean`, `String`, `u64`, `bool`, `Decimal` 같은 타입은 경계 어댑터와 허용 목록 파일에만 있다 (docs/harness.md 3.4, 4.2).

## 언어

문서와 사용자 화면은 한국어다. 코드 식별자는 영어다.

구현 규칙의 원본은 [docs/agents/implementer.md](docs/agents/implementer.md)다. Antigravity 세션에는 `.agents/hooks.json`(`harness/antigravity-hooks/`)이 기존 단일 정책 원본을 강제하며, 적용 조건과 남은 빈틈은 [docs/harness.md](docs/harness.md) 7.4와 `just known-gaps`에 적는다.

Codex를 다시 쓸 때만 해당: Codex 시작 전에 프로젝트 신뢰와 훅 신뢰를 각각 확인한다. 기존 세션에 새 훅이 자동 적용된다고 가정하지 않는다.
