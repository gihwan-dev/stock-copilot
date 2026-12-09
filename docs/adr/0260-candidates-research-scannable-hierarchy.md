# ADR 0260: 새 종목 후보 탭 3초 스캔 위계 개편 및 정보 밀도 다이어트

- 상태: 제안
- 날짜: 2026-12-09
- 결정한 사람: 항목 181 (사용자 피드백 기반 `새 종목 후보` 탭 프런트엔드 UI/UX 전면 개편)
- 관련 작업: `gihwan-dev/redesign-candidates-ux`, 항목 181, ADR 0250, ADR 0253
- 반영한 코드: `apps/desktop/src/shared/ipc/dashboard-research-rows.ts`, `apps/desktop/src/shared/ipc/index.ts`, `apps/desktop/src/features/research/messages.ts`, `apps/desktop/src/features/research/model/candidate-view.ts`, `apps/desktop/src/features/research/ui/CandidateFocusPanel.tsx`, `apps/desktop/src/features/research/ui/CandidateFocusPanel.test.tsx`, `apps/desktop/src/features/research/ui/CandidateExtraEntries.tsx`, `apps/desktop/src/features/research/ui/ComparisonReviewCells.tsx`, `apps/desktop/src/features/research/ui/DeterministicPanels.tsx`, `apps/desktop/src/features/research/ui/ComparisonGridPanel.tsx`, `apps/desktop/src/features/research/ui/DashboardResearch.tsx`, `apps/desktop/src/features/research/ui/ComparisonGridPanel.test.tsx`, `apps/desktop/src/features/research/ui/DeterministicPanels.test.tsx`, `apps/desktop/tests/screen-stress-audit.test.mjs`, `apps/desktop/tests/r17-r20-deterministic-ux.test.mjs`

## 맥락

실앱 대시보드 `새 종목 후보` 탭 스크린샷 검토에서 다음 세 가지 핵심 사용성 결함이 확인되었다.

1. **`추천·검토` 열 5줄 텍스트 벽과 유니코드 점 기호 소음**: 한 셀 안에 등급 배지(`중립 관찰 ●●●○○`), 뜻이 겹치는 tier 문구(`주의 필요`), 행동 지침 없는 내부 통계어(`백분위 100.0 점`), 주의 신호(`중기 추세 하회`), 모든 행마다 반복되는 회계연도(`사업보고서 2025 년 기준`)가 5줄로 쌓여 정량 숫자 열보다 텍스트 덩어리가 시선을 독점했다.
2. **새 후보와 보유 종목 혼재 및 행별 무거운 액션 버튼**: 탭 제목이 `새 종목 후보`인데도 점수순 단일 표 첫 행에 보유 종목이 같은 무게로 섞여 무엇이 새 추천 후보인지 3초 안에 읽히지 않았고, 매 행마다 역할 배지·시장 배지·종목명·코드·테두리 `종목 상세` 버튼 5개 요소가 가로로 늘어섰다.
3. **표와 하단 AI 분석 텍스트의 단절**: 상단 비교표를 읽은 뒤 한참 내려가야 종목별 AI 서술(`이유`·`위험`·`확인 조건`)이 다시 길게 펼쳐져 시선이 위아래로 왕복했다.

## 결정

| 결정                                                                                                                                                                                                                                                                                                                                                                                       | 근거                                                                                                                                                                                                    | 버린 대안                                                                                                |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `CandidateFocusPanel.tsx`를 신설해 `새 종목 후보` 최상단에 `strongRecommend`·`positiveReview` 상위 최대 3종목을 핵심 후보 블록(등급 배지, 클릭 가능한 종목명, `코드 · 시장`, 종합점수, 상위 2개 강점 축, 주의 신호, 매칭 AI 요약 `Disclosure`)으로 먼저 제시하고, 적극 추천 후보가 없으면 1줄 결론 문구를 즉시 표시한다                                                                    | 탭 진입 3초 안에 지금 주목할 새 후보 유무와 핵심 근거를 즉시 파악할 수 있고, 매칭 AI 요약(`이유`·`위험`·`확인 조건`)을 같은 자리에서 펼쳐 표와 하단 문단의 시선 왕복을 없앤다                           | 전체 표를 그대로 맨 위에 두고 하단에 모든 AI 서술문을 기본 펼침 유지, Rust 백엔드 DTO 변경               |
| `ComparisonGridPanel.tsx`에서 `candidateRows`와 `heldRows`를 분리해 기본 비교표에는 `새 후보`만 표시하고, 보유 기준선은 표 하단 `보유 종목과 비교 보기` `Disclosure`로 접어 둔다(선택한 시장에 보유 종목만 남은 경우 안내 문구와 함께 기준선 표를 바로 표시한다). 공통 회계연도는 표 아래 단일 각주(`FiscalFootnote`)로 통합한다                                                           | 탭 목적(`새 종목 후보`)에 맞게 새 후보가 첫 행부터 바로 읽히며, `Table.Body group`(보호된 `TableCells.tsx`의 고정 `colSpan`)을 건드리지 않고도 행별 `[보유 중]`/`[새 후보]` 배지 반복을 완전히 제거한다 | 보호 파일/공유 `TableCells.tsx`의 `RowGroupCell` `colSpan` 수정, 단일 표에 보유 종목과 새 후보 혼합 유지 |
| `DeterministicPanels.tsx`의 `종목` 열을 `보유 종목` 탭(`HoldingsCard`)과 동일한 2줄 구조(클릭 가능한 `DataText onPress` 종목명 + `코드 · 시장` 모노스페이스 코드)로 단순화하고, `ComparisonReviewCells.tsx`에서 유니코드 점(`●●●●●`), `tier` 중복 문구, `백분위`, 행별 `사업보고서` 문구를 제거해 `판정` 열을 `[등급 배지 (+ 교체 검토/+N점 우위)]` + 선택적 주의 1줄(최대 2줄)로 압축한다 | 표의 시각 소음과 행 높이를 크게 줄여 숫자 열 스캔을 회복하고, `impeccable` craft-floor 기준(유니코드 점 기호 배제, 명확한 시각 위계)과 앱 내부 상호작용 패턴(`DataText onPress`)을 일관되게 맞춘다      | 매 행 테두리 `종목 상세` 버튼 유지, 등급 배지에 유니코드 점 유지                                         |
| 프런트엔드 전용 변경으로 제한해 Rust 도메인·IPC DTO 스키마와 `shared/ds` 보호 파일을 건드리지 않는다. 상위 2개 강점 축 선별은 `candidate-view.ts`에서 숫자 변환(`Number`/`parseFloat`) 없이 고정 자릿수 패딩 문자열 비교로 표시 정렬만 수행한다                                                                                                                                            | 백엔드 계약(`QuantComparisonRowView`)과 `AGENTS.md` 규칙 7(도메인 계산 분리)·4.2(숫자 변환 금지)를 그대로 지키면서 UI/UX만 전면 개편한다                                                                | 백엔드에 별도 `topFactors` 필드 추가, 프런트엔드에서 `parseFloat` 사용                                   |

## 시장 전환과 분석 펼침 동작

- 국내·미국을 전환하면 후보 표, 보유 기준선, 종목별 AI 분석에 같은 시장 필터를 적용한다. 종목 지정이 없는 공통 분석은 양쪽에 유지한다. 종목의 시장은 전체 비교 행을 우선하며, 행이 없을 때는 숫자를 하나 이상 포함한 영문 대문자·숫자 여섯 자리 코드를 국내로 분류한다.
- 시장별 추천 후보는 한 번 선별해 상단 요약과 나머지 분석의 구분에 함께 사용한다. 카드 안의 ‘주목할 새 후보’는 본문 라벨로 표시하고, 각 후보의 요약 버튼에 종목명을 붙여 펼칠 대상을 구분한다.
- 핵심 후보의 ‘교체 검토’는 중립 배지로 표시한다. ‘점 우위’에는 실제 양의 차이만 표시하며 동점은 생략한다. 표의 주의 문구에도 핵심 후보와 같은 경고 색을 적용한다.
- 100점 만점 안내는 표 캡션에 두고, 각주에는 비어 있지 않은 사업보고서 연도만 한 번씩 표시한다. 연도가 없으면 연간 사업보고서 기준이라고 안내한다.
- 추가 분석에서도 상세가 있는 종목은 이름으로 연다. 종목명 없이 코드만 있으면 ‘종목 상세’ 버튼을 제공한다.

## 검증

- `node harness/knip-check/check.mjs`: 미사용 파일·내보내기 0건 확인.
- `pnpm --dir apps/desktop exec tsc --noEmit`, `pnpm --dir apps/desktop exec eslint --max-warnings 0 src`, `pnpm --dir apps/desktop exec prettier --check src ../../docs/adr/0260-candidates-research-scannable-hierarchy.md`: 타입·린트·포맷 오류 0건 확인.
- `pnpm --dir apps/desktop test -- --run src/features/research` 및 `pnpm --dir apps/desktop test -- --run`: `ComparisonGridPanel.test.tsx`, `DeterministicPanels.test.tsx`와 전체 데스크톱 단위 테스트 통과 확인.
- `node --test apps/desktop/tests/screen-dashboard-fill.test.mjs apps/desktop/tests/screen-stress-audit.test.mjs apps/desktop/tests/r17-r20-deterministic-ux.test.mjs apps/desktop/tests/u25-ux6-terms.test.mjs`: `screen-dashboard-fill.test.mjs` 무변경 통과, 960×640 라이트·다크 스트레스 감사(`주목할 새 후보`, 8행 새 후보 표, 2행 보유 기준선 `Disclosure`, 클릭 상세 이동, 점 기호 0건, 겹침·잘림 0건) 및 UX-6 금지어 0건 통과 확인.
- `node harness/workflow/sync-protected.mjs --write` 및 `--check`: 0 failure(s) 확인.

## 남은 한계

- 기존 보호 테스트 2건(`apps/desktop/tests/screen-stress-audit.test.mjs`, `apps/desktop/tests/r17-r20-deterministic-ux.test.mjs`)은 개편 전 문구(`우선 추천 ●●●●●`, `긍정 검토 ●●●●○`, `지금 우선 검토`)와 단일 표 `종목 상세` 버튼을 직접 단언해 새 UI 계약에 맞게 갱신했으며, 독립 리뷰와 메인 병합 관문에서 함께 검토한다.
- 보유 종목이 많고 새 후보도 많은 경우에도 기본 비교표는 새 후보만 먼저 표시하므로, 보유 종목과 후보를 동시에 나란히 비교하려면 하단 `보유 종목과 비교 보기`를 한 번 펼쳐야 한다.
