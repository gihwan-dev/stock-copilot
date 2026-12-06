# 채팅 플로팅 패널 윗변을 화면 머리줄의 실제 높이에 묶는 결정 기록 (ADR 0173 경량 절차)

`chat-panel-header-clearance.md`의 '패널 위치' 줄을 이 기록이 대신한다. 그 기록의 '덮는 범위'와 기존 테스트는 그대로다.

| 항목 | 정한 것 | 다른 선택지 |
|---|---|---|
| 문제 | 펼친 패널이 머리줄 최소 높이(`mt-space-12`, 3rem)만큼만 비웠다. 머리줄(`Page`의 `header`, `flex-wrap`)이 긴 제목으로 두 줄이 되거나 버튼이 늘어 둘째 줄로 밀리면 머리줄이 3rem보다 높아진다. 그러면 오른쪽 끝 버튼이 다시 패널 아래로 들어갔다. 수정 전 코드로 새 테스트를 돌리면 84개 조합 중 46개에서 버튼이 가려진다 | |
| 패널 위치 | CSS 앵커 위치로 묶는다. `Page` 머리줄에 `anchor-page-header`(`anchor-name: --page-header`)를 단다. 펼친 패널에는 `top-below-header`(`top: anchor(--page-header bottom, toolbar-height)`)와 `mt-space-1`을 준다. 패널 윗변은 늘 머리줄 아래 끝에서 4px 아래다. 효과 훅·ref 콜백·DOM 측정 없이 브라우저 배치만으로 따라간다 | `ResizeObserver`로 높이를 재서 넘김(효과 훅·ref 콜백 금지 규칙에 걸림), 패널을 `Page` 안 머리줄 아래 영역에 둠(스크롤 화면에서 머리줄과 함께 스크롤 영역 안에 있어 패널이 내용과 같이 움직임), 머리줄을 셸로 올림(모든 화면 구조 변경) |
| 스크롤 | 앵커가 패널의 기본 앵커(`position-anchor`)가 아니어서 `anchor()`는 스크롤하기 전 위치로 계산된다. 머리줄이 스크롤로 사라져도 패널은 움직이지 않는다(실측: 설정 화면 끝까지 내려도 패널 윗변 그대로) | 기본 앵커로 둠(패널이 내용과 같이 위로 밀림) |
| 머리줄 없는 화면 | `Page` 머리줄이 없는 화면(종목 상세처럼 카드 머리에 '닫기'가 있는 화면)은 `anchor()`의 대체값 `toolbar-height`를 써서 이전과 같이 3rem+4px를 비운다 | 대체값 0(종목 상세의 '닫기'가 가려짐) |
| 앵커를 모르는 WebKit | 같은 유틸리티에 `top: toolbar-height`를 먼저 둔다. `anchor()`를 모르는 엔진(macOS 13·Safari 18 이하 WebView)은 둘째 선언을 버리고 이전과 같은 3rem 고정으로 돌아간다. 빌드된 CSS에 두 선언이 모두 남는 것을 확인했다 | `@supports` 블록(생성기가 유틸리티당 선언 하나만 만든다) |
| 바꾼 보호 파일 | 유틸리티 원본 `apps/desktop/eslint/ds-design-usage.mjs`·허용 목록 `apps/desktop/eslint/ds-classes.mjs`, 이 둘에서 다시 만든 `apps/desktop/src/shared/ds/theme.css`·`harness/ds-style/utilities.json`, 새 테스트를 더한 `apps/desktop/tests/chat-panel-overlap.test.mjs`, `theme.css` 고정 기대값에 새 유틸리티를 더한 `apps/desktop/tests/ds-generation.test.mjs`, 도구(`--write`)로 다시 만든 `.codex/config.toml`·`harness/claude-hooks/hashes.json` | |
| 테스트 | `chat-panel-overlap.test.mjs`에 새 테스트 하나를 더한다(기존 세 테스트는 그대로). `Page` 머리줄이 있는 5개 장면(기존 6개 중 종목 상세 제외)과 상태 띠로 머리줄이 내려가는 `home-update-ready`·`home-self-check`, 모두 7개 장면을 최소·중간·넓은 창에서 돈다(두 원인·넓게·좁게까지 84개 조합). 각 조합에서 머리줄을 두 가지로 두 줄로 만든다. 하나는 제목을 길게 해 제목이 두 줄이 되고 버튼이 옆에 남는 경우, 다른 하나는 버튼을 더해 대상 버튼이 둘째 줄 오른쪽 끝으로 밀리는 경우다. 두 경우 모두 넓게·좁게 보기에서 패널 윗변이 머리줄 아래 끝보다 아래이고, 패널이 펼친 직후보다 내려갔으며, 대상 버튼을 `elementFromPoint`로 누를 수 있는지 본다 | |
