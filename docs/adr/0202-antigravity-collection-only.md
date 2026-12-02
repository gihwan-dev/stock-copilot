# Antigravity는 수집 실행만 돌리고 프롬프트를 stdin으로 넘긴다

## 배경

ADR 0201의 Antigravity(`agy` CLI) 어댑터에는 세 가지 문제가 있었다.

- `verify_isolation`이 검사 없이 통과를 돌려주고, 분석 실행의 MCP 연결을 버린 채 일반 실행으로 넘겼다. 분석 실행은 "앱 MCP 도구만, 웹 도구 없음"이어야 한다(`docs/open-issues.md` 3장).
- 프롬프트를 `agy -p <prompt>` 명령 인자로 넘겨 같은 PC의 다른 프로세스가 `ps`로 전문을 볼 수 있었다.
- `interrupt`가 아무 일도 하지 않았다.

## 실측 (agy 1.5.21, 2026-12-02, 계좌 데이터 없이)

| 항목 | 결과 |
|---|---|
| 프롬프트 stdin 입력 | `--input-format stream-json --output-format stream-json`이면 stdin에서 한 줄에 `{"event":"user","message":{"content":…}}` 하나씩 읽는다. `-p`는 값이 필수이고 `-p -`는 stdin을 읽지 않는다 |
| 슬래시 명령 | `--disable-slash-commands`를 주면 `/`로 시작하는 프롬프트도 글자 그대로 보낸다 |
| 도구 목록 제한 | 없다. `--settings`는 `tools`, `disabledTools`, `enabledTools`, `mcpServers` 키를 모르는 설정으로 거부한다. `init` 이벤트의 도구 목록은 항상 60개 전부다 |
| 권한 거부 규칙 | `--settings`의 `permissions.deny`에 `command(*)`, `write_file(*)`, `read_file(*)`를 넣으면 해당 도구 호출이 `ERROR` 단계로 끝난다 |
| 웹 검색 차단 | 못 한다. `search_web`에는 대응하는 권한 동작이 없어 `toolPermission: "strict"`와 모든 거부 규칙을 함께 줘도 그대로 실행됐다 |
| 입력 없이 닫기 | stdin을 바로 닫으면 `init` 이벤트만 내고 모델 호출 없이 종료 코드 0으로 끝난다 |
| 수집 설정에서 남는 도구 | 수집 설정으로 띄운 모델에게 물으니 `open_browser_url`, `read_url_content`, `generate_image`는 제공되지 않는다고 답했고 호출 단계도 없었다. 모델의 말이지 호출로 확인한 것은 아니다. 이미지 생성은 하위 에이전트(`invoke_subagent`)로만 닿는다고 답했다 |
| `HOME`의 스킬 | 수집 설정으로 띄워도 `HOME` 아래 스킬 목록을 읽어 들인다 |

## 결정

1. **분석 실행은 Antigravity에서 실패로 닫는다.** `search_web`을 끌 방법이 없으므로 보유 내역을 아는 실행을 맡기지 않는다. `run`의 분석 입력과 `run_with_mcp`·`resume_with_mcp`는 프로세스를 띄우지 않고 `Unavailable`을 돌려주고, `verify_isolation(Analysis)`·`verify_with_mcp`는 `Rejected(Tools)`를 돌려준다.
2. **`resume`은 수집 입력도 거부한다.** 이어 하기는 대화 기록 전체를 프롬프트로 보내는데, 수집 실행에는 이어 하기를 부르는 곳이 없다. 쓰이지 않는 경로로 대화 기록이 나갈 수 있어 닫았다.
3. **허용 규칙은 `AiModelChoice::fit_for(task)` 하나다.** Antigravity 모델은 수집 작업에만 맞는다. `AiPreferences::set_task`가 이 규칙으로 맞지 않는 모델을 그 작업의 기본 모델로 바꾸고 강도는 그대로 둔다. 저장소에서 읽을 때도 `restore`가 `set_task`를 거치므로, v0.5.23~0.5.26에서 분석 작업에 Antigravity 모델을 저장한 행은 읽는 순간 기본 모델로 옮겨진다. 옮겨진 뒤에는 강도만 바꿔도 거부되지 않는다.
4. **옮긴 것은 한 번 알린다.** `restore`는 옮긴 행이 있으면 `StoredChoices::Moved`를 남긴다. 설정 IPC는 그것을 처음 읽을 때 옮긴 값으로 한 번 다시 저장하고(실패하면 진단 로그에 `ai-settings-rewrite failed=<종류>`를 남기고 그 실행에서는 다시 쓰지 않으며, 저장된 행이 그대로이므로 다음 시작 때 다시 시도한다. 실패해도 화면과 실행은 옮긴 값을 쓴다), 그 실행 동안 설정 응답에 `model_notice: "moved"`를 싣는다. 설정 화면은 "기본 모델로 바꿨어요" 문구를 띄운다. 사용자가 모델을 고르거나 앱을 다시 켜면 사라진다. "분석 실행을 Claude로 대신 실행"을 버린 것과 다른 점은 실행 때 몰래 바꾸는 것이 아니라 설정 값 자체를 바꾸고 화면에 그 사실과 바뀐 값을 보여 준다는 것이다.
5. **직접 고른 선택은 저장하지 않고 이유를 돌려준다.** `set_task_model`은 맞지 않는 선택이면 저장하지 않고 바뀌지 않은 설정에 `model_notice: "refused"`를 실어 돌려준다. 설정 화면은 "웹 수집에서만 쓸 수 있는 모델" 문구를 띄운다. 오류 종류 `user-fixable`은 저장소 권한 오류에도 쓰이므로 거부를 오류로 돌려주면 둘을 구분할 수 없다. 이제 작업·예산 저장의 `user-fixable`은 권한 문제뿐이고 화면은 "저장할 권한이 없어요" 문구를 띄운다. `model_notice`는 값이 없으면 응답에 싣지 않는다. 화면은 모델 목록을 따로 거르지 않는다.
6. **수집 실행은 stdin으로 프롬프트를 넘긴다.** 인자는 `--input-format stream-json --output-format stream-json --disable-slash-commands --model <모델> --settings <고정 JSON>`뿐이다.
7. **수집 실행의 도구를 좁히고 스트림으로 확인한다.** 고정 설정은 `toolPermission: "request-review"`, `agentMode: ""`, 거부 규칙 `command(*)`, `write_file(*)`, `read_file(*)`, `mcp(*)`, `execute_url(*)`, `download_url(*)`이다. `init`의 `permission_mode`가 `request-review`가 아니거나 도구 목록이 없으면 거부한다. `search_web`, `read_url_content` 밖의 도구 단계가 `DONE`으로 끝나거나, 이름 없는 도구 단계나 하위 에이전트 단계가 보이면 `Rejected(Tools)`로 프로세스 그룹을 죽이고 답을 내보내지 않는다. 거부 규칙에 막혀 `ERROR`로 끝난 시도는 허용한다.
8. **`verify_isolation(Collection)`은 입력 없이 CLI를 띄워 `init`만 확인한다.** 모델 호출이 없다. CLI가 30초 안에 출력을 닫지 않으면 프로세스 그룹을 죽이고(정리 대기 2초) 실패로 닫는다.
9. **Antigravity CLI 전용 게이트를 제품에서 돌린다.** `RoutedAi`가 `EnsureVerifiedCliVersion`을 Antigravity에만 걸어 조립한다. 버전은 `agy --version` 출력에서 읽고(API 키를 넘기지 않는다, 한 번에 5초 상한), 수집 점검은 8번의 `init` 확인이다. 모델 호출이 없다. Antigravity는 분석 실행을 맡지 않으므로 게이트의 분석 점검은 묻지 않고 통과로 둔다. 확인한 버전 목록은 메모리에만 두어 앱을 켤 때마다 다시 확인한다.
   - **점검은 전용 스레드(`web-model-check`)에서만 돈다.** 요청한 쪽의 실행기 스레드에서는 돌지 않는다. 수집 작업이 Antigravity로 지정돼 있으면 앱 시작 때 한 번 시작하고, 아니면 Antigravity로 가는 첫 수집 요청이 시작한다. 같은 때에는 하나만 돈다.
   - **점검 한 번의 상한은 42초다**(`antigravity::CHECK_LIMIT`: 버전 5초 × 2 + `init` 30초 + 정리 2초). **요청이 점검 결과를 기다리는 상한은 45초다**(`WEB_MODEL_WAIT_LIMIT`). 두 값은 테스트가 고정한다. 45초가 지나면 그 요청만 `Unavailable`로 끝나고 점검은 계속 돈다.
   - **기다리는 요청은 멈춤 신호를 본다.** `RoutedAi::interrupt(실행 ID)`가 오면 그 ID로 기다리던 요청은 점검이 끝나지 않아도 바로 `Unavailable`로 돌아온다. 대화의 웹 조사(`ChatWebResearch`)는 수집 실행이 시작되기를 기다리는 동안에도 대화의 멈춤 신호를 보고, 멈추면 기다림을 끝내고 그 실행 ID로 `interrupt`를 부른다.
   - **실패는 둘로 나눈다.** 확정 실패는 `init` 거부(권한 모드·도구 목록)와 점검 중 버전이 바뀐 경우다. 앱을 다시 켜거나 수집 모델을 다시 저장할 때까지 Antigravity로 가는 수집을 막는다. 일시적 실패는 CLI 실행 실패·시간 초과와 버전을 읽지 못한 경우(CLI 없음 포함)다. 실패한 시각을 남기고, 300초(`WEB_MODEL_RETRY_SECONDS`)가 지난 뒤 처음 오는 Antigravity 수집 요청이 다시 점검한다. 그 전의 요청은 점검 없이 바로 `Unavailable`이다. 타이머로 혼자 다시 돌지는 않는다.
   - Claude와 Codex로 가는 실행은 이 게이트를 거치지 않는다. Antigravity가 없거나 점검에 실패하거나 점검이 도는 중이어도 꺼지거나 기다리지 않는다.
   - 막힌 사실은 고급 > 상태의 AI 카드에 한 줄로 보인다. 상태 응답의 `web_model`이 확정 실패면 `"blocked"`, 일시적 실패면 `"retrying"`이고 문구가 다르다. 그 밖에는 싣지 않는다. 점검이 끝나면 `SelfCheckChanged`를 낸다.
   - **수집 작업의 모델을 저장하면 점검 결과를 지운다.** 어떤 모델로 바꾸든 점검 전 상태로 돌아가고 `SelfCheckChanged`를 내므로 상태 화면의 문구가 사라진다. 다시 Antigravity를 골랐다면 다음 수집 요청이 새로 점검한다. 그때 돌던 점검의 결과는 버린다. 저장이 실패하면 지우지 않는다.
   - `RoutedAi::verify_isolation`은 Claude 통과 뒤 Antigravity에도 묻는 동작을 그대로 두지만 제품에서 부르는 곳은 아직 없다. Claude까지 포함한 게이트(AI-16 제품 연결)는 Claude 사전 점검이 실제 모델 호출이고 확인한 버전 저장소와 AI를 끄는 경로가 없어 이 결정의 범위 밖이다.
10. **`interrupt`는 실행 ID로 찾은 프로세스 그룹에 KILL을 보낸다.**

## 버린 대안

| 대안 | 버린 이유 |
|---|---|
| 작업 폴더의 `.agents/mcp_config.json`으로 앱 MCP를 붙이고 거부 규칙으로 분석 실행 허용 | `search_web`이 남아 보유 내역이 검색어로 나갈 수 있다 |
| `--agent`로 도구를 줄인 전용 에이전트 사용 | ADR 0201이 할당량 4배 소모로 금지했다 |
| 프롬프트를 0600 임시 파일로 전달 | CLI가 stdin을 지원하므로 필요 없다 |
| 분석 실행을 Claude로 대신 실행 | 사용자가 고른 모델과 다른 모델이 답한 것을 알 수 없다 |
| 이전에 저장된 선택을 그대로 두고 실행만 실패 | 화면에는 이유가 안 보이고 강도만 바꿔도 저장이 거부됐다 |
| 설정 응답에 작업별 허용 모델 목록을 실어 화면이 그것으로 거르기 | IPC 응답 형태와 기존 테스트 고정값을 바꿔야 한다. 기존 테스트를 바꾸지 않는 범위에서는 거부와 안내로 같은 결과를 낸다 |

## 수집 실행이 아는 것

수집 프롬프트는 `CollectionQuery`에서만 만들어진다.

| 종류 | 프롬프트에 들어가는 것 |
|---|---|
| `CodeTopics` | 종목 코드 목록과 코드가 정한 주제 이름. 브리핑은 앱이 아는 종목의 코드를, 분석 실행의 웹 조사는 분석 실행이 고른 코드를 넣는다 |
| `MarketOutlook` | 사용자가 승인한 조사 문구 |
| `UserMessage` | 사용자가 대화창에 쓴 글 전문 |

앱이 가진 보유 수량·평단·계좌 금액은 어느 종류에도 넣지 않는다. 어떤 종목을 아는지는 종목 코드로 드러난다(`docs/open-issues.md` 3장이 받아들인 낮은 대역 통로). 그리고 `UserMessage`는 사용자가 쓴 글을 그대로 보내므로 사용자가 직접 적은 보유 내역은 검색어로 나갈 수 있다. 이는 Claude 수집 실행과 같은 조건이고 `docs/open-issues.md` 3장의 결정이다.

## 남은 위험

- 스트림 검사는 사후 탐지다. 허용 밖 도구는 단계가 끝난 뒤에야 실행을 죽인다. 수집 실행이 아는 것이 위 표로 한정되므로 받아들인다.
- `read_url_content`가 수집 설정에서 실제로 불리는지는 호출로 확인하지 못했다. 불리지 않으면 수집은 `search_web`만으로 돈다.
- `agy`는 대화를 `HOME` 아래에 저장하고 `HOME`의 스킬을 읽는다. 수집 프롬프트가 거기에 남고, 스킬 본문이 모델에 들어간다.
- 일시적 실패 뒤 300초 동안은 원인이 사라져도 Antigravity 수집이 막혀 있다. 수집 모델을 다시 저장하면 바로 다시 점검한다.
- 멈춤 신호가 없는 수집 요청(브리핑·예약 수집 등 대화 밖 호출)은 점검이 도는 동안 최대 45초를 기다린다. 스레드를 막지는 않는다.
- 다시 저장 실패의 진단 기록은 진단 로그 파일에만 남고 화면에는 보이지 않는다. 기록 자체는 단위 테스트로 고정하지 못했고(전역 로그 파일), 다시 시도 횟수만 테스트로 고정했다.
- 옮겼다는 알림은 설정 화면에만 뜬다. 옮긴 뒤 그 실행 동안 설정 화면을 열지 않으면 알림을 보지 못한다.
- 대화 IPC에 Antigravity 모델 이름을 직접 넘기면 실행이 일반 "사용할 수 없음" 문구로 실패한다. 화면은 그 이름을 보내지 않는다.
- 어댑터가 `modelProvider`를 지정하지 않으므로 `GEMINI_API_KEY`가 있어도 CLI에 저장된 로그인으로 요청이 나갈 수 있다. ADR 0201의 "API 키일 때만 켠다"는 의도와 다를 수 있어 따로 확인이 필요하다.
- Codex 어댑터의 `interrupt`도 아무 일을 하지 않는다. 이 결정의 범위 밖이다.
