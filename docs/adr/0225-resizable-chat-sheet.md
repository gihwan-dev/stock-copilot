# ADR 0225: 떠 있는 채팅 시트를 가장자리에서 크기 조절하고, 넓게·좁게 보기와 목록 접기를 없앤다

- 상태: 제안
- 날짜: 2026-12-07
- 결정한 사람: 주인 요청("채팅 UI/UX 개선좀 하자. 패딩 이런거 추가해서", "쓸데 없는 기능 빼고 좌측 채팅 리스트는 라운드 빼고. 이상한 접기 버튼 빼고. 사이드 채팅 시트 전체가 그냥 리사이즈 가능하게", "채팅 보내면 그 아래 버튼이 레이아웃 시프팅이 있는데?"), 메인 봇(stock copilot, 주인 위임)의 과제 지시와 PR #46 독립 리뷰·재리뷰
- 관련 작업: `gihwan-dev/chat-ui-polish`(PR #46), `docs/adr/chat-floating-action-decisions.md`, `docs/adr/chat-panel-header-anchor.md`
- 반영한 코드: `apps/desktop/src/shared/ds/ShellFloat.tsx`(`ResizableSheet`, `AssistantSheet`), `apps/desktop/src/shared/ds/AppShell.tsx`(`ShellAssistant`), `apps/desktop/src/shared/platform/input.ts`(`sheetLimits`, `readSheetShare`, `saveSheetShare`), `apps/desktop/src/shared/ds/ConversationTree.tsx`, `apps/desktop/src/shared/ds/ChatInput.tsx`, `apps/desktop/src/app/assistant.tsx`, `apps/desktop/eslint/ds-design-usage.mjs`, `apps/desktop/eslint/ds-classes.mjs`, `apps/desktop/eslint/boundaries.mjs`, `apps/desktop/tests/chat-panel-overlap.test.mjs`, `apps/desktop/tests/chat-composer-steady.test.mjs`

## 맥락

떠 있는 채팅 시트는 머리의 "채팅 넓게 보기"·"채팅 좁게 보기" 버튼으로 두 가지 폭만 고를 수 있었다. 왼쪽 대화 목록에는 "채팅" 제목 행을 눌러 목록 패널을 접는 화살표가 있었고, 행은 둥근 모서리였다. 주인은 쓸모없는 기능과 접기 버튼을 빼고, 둥근 모서리를 없애고, 시트 전체를 가장자리에서 원하는 폭으로 끌어 조절하기를 요청했다.

시트는 본문 위에 겹쳐 떠 있다. 크기 조절 그룹이 본문 너비 전체를 차지해야 시트 폭을 본문 대비 비율로 다룰 수 있다. 그러면 시트 왼쪽의 빈 영역이 본문 클릭을 가로채지 않아야 한다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 디자인 시스템에 유틸리티 `pointer-pass`(`pointer-events: none`)와 `pointer-catch`(`pointer-events: auto`)를 더한다(`ds-design-usage.mjs`의 생성 유틸리티, `ds-classes.mjs`의 키워드, 다시 생성한 `theme.css`와 `harness/ds-style/utilities.json`). 클래스는 `shared/ds` 안에서만 쓴다 | 바깥 틀(`aside[aria-label="AI 채팅"]`)은 본문 전체를 덮는 크기 조절 그룹을 담는다. 틀은 `pointer-pass`로 클릭을 본문에 넘기고, 시트·분리선·런처만 `pointer-catch`로 받는다 | 인라인 style이나 DOM 스타일 변경(DS 규칙이 막는다), 시트를 본문 옆 칸으로 바꾸기(겹쳐 뜨는 시트라는 기존 결정과 머리줄 아래 시작 규칙이 바뀐다) |
| 바깥 틀 안에 `react-resizable-panels`의 Group을 두고 빈 영역 패널(`assistant-gap`), 분리선, 시트 패널(`assistant-sheet`) 순서로 놓는다. 시트는 최소 448px, 최대 85%다. 분리선은 끌기와 키보드(화살표, Home, End)로 조절한다 | 448px는 머리줄 한 줄, 작성칸 힌트 한 줄, 목록 최소 144px와 본문 50%를 함께 담는 가장 좁은 폭이다. 85%는 본문 왼쪽에 잡을 곳을 남긴다. 앱 최소 창 960px에서도 두 한계가 부딪히지 않는다 | rem 최소값(DS가 길이 문자열을 막는다), 넓게·좁게 두 단계 유지 |
| 닫힌 상태에서도 Group은 계속 배치하고 시트만 숨긴다. 분리선은 `disabled`와 `aria-hidden`이다 | `display:none`인 Group은 배치를 잘못 계산해 닫을 때 폭을 잘못 저장하고, 다시 열 때 튄다 | 닫힐 때 Group 숨기기 |
| 폭은 `localStorage`의 `stock-copilot.chat-sheet-share`에 비율(%)로 둔다. 사용자가 끌거나 키보드로 조절했을 때만(`onLayoutChanged`의 `isUserInteraction`) 제약 적용 전 배치(`requestedLayout`)를 저장한다. 분리선 더블클릭은 라이브러리가 imperative로 초기화하므로(`isUserInteraction=false`) 따로 그 폭을 저장한다. 읽은 값은 `clampPanelShare`로 20~85%에 자른다 | 창을 좁히면 448px 하한 때문에 비율이 올라간다. 크기 변화마다 저장하면 창을 넓혀도 사용자가 고른 폭을 잃는다(PR #46 리뷰에서 39.7 → 52.6으로 재현) | 모든 `onResize` 저장, px 저장(창 크기에 따라 같은 오염이 생긴다) |
| 머리의 넓게·좁게 보기 버튼(`shell.widenChat`, `shell.narrowChat`)과 목록 접기 화살표·접히는 목록 패널, 목록의 보이는 "채팅" 제목을 없앤다. "새 채팅"은 목록 맨 위의 평평한 행이다. 행은 둥근 모서리 없이 평평하다 | 주인 요청이다. 폭은 가장자리 끌기가 대신한다. 목록은 시트 폭의 30%에서 시작해 144px~35%로 조절된다 | 버튼을 남기고 끌기를 더하기(같은 일을 두 방법으로 한다, P-1) |
| "채팅 작게 접기" 버튼과 데이터 전송 고지(`Disclosure`)는 남긴다 | 작게 접기는 채팅을 닫는 유일한 수단이고, 고지는 안전 문구다 | |
| 작성칸은 보내기와 멈추기를 한 자리에서 바꿔 보인다. 보내는 중에도 작성칸 높이, 힌트, 버튼 위치와 폭이 같다 | 보내면 버튼 줄이 밀리는 흔들림을 없앤다(주인 요청). `chat-composer-steady.test.mjs`가 고정한다 | "보내는 중"과 멈추기 두 버튼 |

### 검증

- `chat-panel-overlap.test.mjs`: 기본·최소 448px·최대 85% 폭 회차에서 시트 상자를 측정해 머리줄 버튼 도달과 두 줄 머리줄 아래 시작을 본다. 열린 시트 왼쪽과 닫힌 상태에서 본문 버튼이 틀에 막히지 않는지 본다. 폭이 사용자 조절(끌기, 키보드, 더블클릭) 때만 저장되고 좁은 창과 새로고침을 거쳐도 유지되는지 본다.
- 저장을 크기 변화마다 하게 되돌리거나, 더블클릭 저장을 빼거나, 바깥 틀의 `pointer-pass`를 빼면 해당 테스트가 실패함을 확인했다.

## 남은 한계

- 분리선의 `aria-valuenow`·`aria-controls`는 라이브러리가 분리선 앞 패널(빈 영역 `assistant-gap`)로 계산하고 prop으로 덮어쓸 수 없다. 그래서 "채팅 너비 조절"의 값은 채팅 폭이 아니라 빈 영역 비율로 읽힌다(채팅 85%면 15). 시트를 앞 패널로 두려면 DOM 순서를 뒤집어야 하고, 그러면 왼쪽 빈 영역과 오른쪽 시트 배치, 끌기와 키보드 방향이 함께 바뀐다. Home은 시트 최대, End는 시트 최소다.
- 분리선 더블클릭은 50%가 아니라 이번 실행에서 시트를 처음 그릴 때의 폭(저장값)으로 돌아간다. 진짜 기본값으로 되돌리려면 저장값을 지우고 시트를 다시 마운트해야 한다.
- 시트 왼쪽 가장자리에서 10px 안쪽의 본문 클릭은 라이브러리의 손잡이 여유로 크기 조절로 잡힌다.
- 긴 대화 제목은 한 줄 말줄임 대신 줄바꿈된다. DS overflow 정책은 말줄임을 ScrollArea, Text, Heading에만 허용한다.
