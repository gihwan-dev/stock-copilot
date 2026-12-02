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

## 결정

1. **분석 실행은 Antigravity에서 실패로 닫는다.** `search_web`을 끌 방법이 없으므로 보유 내역을 아는 실행을 맡기지 않는다. `run`·`resume`의 분석 입력과 `run_with_mcp`·`resume_with_mcp`는 프로세스를 띄우지 않고 `Unavailable`을 돌려주고, `verify_isolation(Analysis)`·`verify_with_mcp`는 `Rejected(Tools)`를 돌려준다.
2. **고를 수 없게 한다.** `AiModelChoice::fit_for(task)`가 Antigravity 모델을 수집 작업에만 허용한다. `set_task_model`은 그 밖의 작업에 대한 선택을 저장하지 않고 `user-fixable`로 거부하고, 설정 화면은 해당 행에서 선택지를 숨긴다. 이전에 저장된 선택은 그대로 보이되 실행은 1번에 따라 실패한다. Claude로 조용히 바꿔 돌리지 않는다.
3. **수집 실행은 stdin으로 프롬프트를 넘긴다.** 인자는 `--input-format stream-json --output-format stream-json --disable-slash-commands --model <모델> --settings <고정 JSON>`뿐이다.
4. **수집 실행의 도구를 좁히고 스트림으로 확인한다.** 고정 설정은 `toolPermission: "request-review"`, `agentMode: ""`, 거부 규칙 `command(*)`, `write_file(*)`, `read_file(*)`, `mcp(*)`, `execute_url(*)`, `download_url(*)`이다. `init`의 `permission_mode`가 `request-review`가 아니면 `Rejected(PermissionMode)`, 웹 검색·웹 읽기 밖의 도구 단계가 `DONE`으로 끝나거나 하위 에이전트 단계가 보이면 `Rejected(Tools)`로 프로세스 그룹을 죽이고 답을 내보내지 않는다. 거부 규칙에 막혀 `ERROR`로 끝난 시도는 허용한다.
5. **`verify_isolation(Collection)`은 입력 없이 CLI를 띄워 `init`만 확인한다.** 모델 호출이 없다.
6. **`interrupt`는 실행 ID로 찾은 프로세스 그룹에 KILL을 보낸다.**

## 버린 대안

| 대안 | 버린 이유 |
|---|---|
| 작업 폴더의 `.agents/mcp_config.json`으로 앱 MCP를 붙이고 거부 규칙으로 분석 실행 허용 | `search_web`이 남아 보유 내역이 검색어로 나갈 수 있다 |
| `--agent`로 도구를 줄인 전용 에이전트 사용 | ADR 0201이 할당량 4배 소모로 금지했다 |
| 프롬프트를 0600 임시 파일로 전달 | CLI가 stdin을 지원하므로 필요 없다 |
| 분석 실행을 Claude로 대신 실행 | 사용자가 고른 모델과 다른 모델이 답한 것을 알 수 없다 |

## 남은 위험

- 스트림 검사는 사후 탐지다. 권한 동작이 없는 도구(예: 이미지 생성)는 단계가 끝난 뒤에야 실행을 죽인다. 수집 실행은 종목명과 코드만 알기 때문에 받아들인다.
- 웹 읽기 도구의 스트림 이름은 실측하지 못했다(`read_url_content`, `read_url`로 가정). 이름이 다르면 그 실행은 실패로 닫힌다.
- `agy`는 대화를 `HOME` 아래에 저장한다. 수집 프롬프트가 거기에 남는다.
- 어댑터가 `modelProvider`를 지정하지 않으므로 `GEMINI_API_KEY`가 있어도 CLI에 저장된 로그인으로 요청이 나갈 수 있다. ADR 0201의 "API 키일 때만 켠다"는 의도와 다를 수 있어 따로 확인이 필요하다.
- Codex 어댑터의 `interrupt`도 아무 일을 하지 않는다. 이 결정의 범위 밖이다.
