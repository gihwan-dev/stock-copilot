---
name: stock-collect
description: 토스 계좌·공시·뉴스·거시 데이터를 stock-collect 도구로 수집해 노션에 적재하고, 소스별·노션 DB별 건수와 실패 사유를 요약한다. "수집 실행", "데이터 수집해 줘", "노션에 쌓아 줘", "마지막 수집 결과", "어제 수집 어떻게 됐어" 같은 요청에 쓴다. 매매·주문·코드 수정에는 쓰지 않는다.
allowed-tools:
  - Bash(secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN -- ./target/release/stock-collect sync --target test)
  - Bash(secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN -- ./target/release/stock-collect sync --target test --app-stopped)
  - Bash(secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN -- ./target/release/stock-collect sync --target data)
  - Bash(secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN -- ./target/release/stock-collect sync --target data --app-stopped)
  - Bash(./target/release/stock-collect report)
disallowed-tools:
  - Edit
  - Write
  - NotebookEdit
---

# stock-collect 수집 스킬

이 스킬은 저장소 루트의 `./target/release/stock-collect`를 정해진 명령으로 실행하고, 도구가 남긴 실행 보고를 읽어 요약만 한다. 수집 순서·재시도·건수 계산은 도구가 정한다. 스킬은 판단하거나 숫자를 만들지 않는다.

## 하는 일은 두 가지뿐이다

1. **수집 실행**: 아래 "실행 명령"을 그대로 실행하고, 끝나면 `./target/release/stock-collect report`로 실행 보고를 읽어 요약한다.
2. **마지막 결과**: 키 없이 `./target/release/stock-collect report`만 실행해 마지막 실행 보고를 요약한다. 수집은 하지 않는다.

요청이 "결과만", "어떻게 됐어"처럼 보기만 원하면 2번만 한다. 그 밖에는 하지 않는다.

## 실행 명령

명령은 저장소 루트에서 아래 줄을 글자 하나 바꾸지 않고 쓴다. 대상은 언제나 `test`다.

```
secret run toss-client-id=STOCK_COLLECT_TOSS_CLIENT_ID toss-client-secret=STOCK_COLLECT_TOSS_CLIENT_SECRET dart-api-key=STOCK_COLLECT_DART_API_KEY fred-api-key=STOCK_COLLECT_FRED_API_KEY notion-stock-collect=STOCK_COLLECT_NOTION_TOKEN -- ./target/release/stock-collect sync --target test
```

- 사용자가 이번 요청에서 "실제(데이터) 페이지"에 쌓으라고 분명히 말했을 때만 끝의 `--target test`를 `--target data`로 바꾼다. 앞선 대화나 추측으로 바꾸지 않는다.
- `--app-stopped`는 스스로 붙이지 않는다. 아래 "앱 종료 확인"에서 사용자가 확인했을 때만 줄 끝에 ` --app-stopped`를 붙여 한 번 다시 실행한다.
- 실행 파일이 없다는 오류(`no such file`, `command not found`)가 나오면 빌드하지 않는다. 사용자에게 저장소 루트에서 릴리스 빌드(`cargo build --release -p stock-collect`)가 필요하다고만 알린다.
- 결과를 읽는 명령은 이것 하나다.

```
./target/release/stock-collect report
```

## 종료 코드에 따라 할 일

`sync`의 종료 코드를 먼저 본다.

| 종료 코드 | 할 일 |
|---|---|
| 0, 4, 9 | `report`를 실행해 요약한다 |
| 그 밖(2, 5, 6, 10 등) | 시작 전에 멈춘 것이다. `report`를 읽지 않는다(이전 실행의 보고다). 표준 오류 한 줄과 코드 뜻만 전한다. 5는 키체인에 키가 없다는 뜻이므로 사용자에게 `secret set`으로 넣도록 안내한다 |

표준 오류에 `실행 보고(last_sync.json)를 쓰지 못했습니다`가 있으면 `report`를 읽지 말고, 보고를 쓰지 못했다는 사실과 `sync` 표준 출력의 줄을 그대로 전한다.

`report`가 15(보고 없음)나 7(형식 틀림)로 끝나면 그 한 줄을 그대로 전하고 추측으로 채우지 않는다.

## 앱 종료 확인

보고의 `toss.exit.code`가 12(`TossLockUnavailable`)이면 토스에 요청하지 않은 것이다. 사용자에게 "Stock Copilot 앱을 완전히 끈 상태인가요?"라고 묻는다. 사용자가 그렇다고 답한 뒤에만 같은 명령 끝에 ` --app-stopped`를 붙여 한 번 다시 실행한다. 답이 없거나 아니라고 하면 다시 실행하지 않는다.

## 요약 형식

숫자는 보고 JSON의 값을 그대로 옮긴다. 더하거나 빼거나 추정하지 않는다. 보고에 없는 값은 "없음"으로 쓴다.

1. 첫 줄: 한 문장 결론. `exit.code` 0이면 "성공", 9이면 "일부 실패", 그 밖은 "실패", 그리고 대상(`target`)과 `finished_at`.
2. 수집 표: `toss.sources`와 `feeds.sources`의 줄마다 소스(`source`), 새 항목(`added`, 없으면 `received`를 "받음"으로), 건너뜀(`skipped`), 실패 사유(`failures`, 비면 "없음"). `feeds.state`가 `skipped_account_check`면 "계좌번호 검사 불가로 건너뜀" 한 줄로 쓴다.
3. 노션 적재 표: `notion.load.tables`의 DB마다 추가·갱신·건너뜀·실패·보관·중복 정리, 마지막 줄에 `notion.load.total`. `held_back_account_match`가 0보다 크면 "계좌번호 일치로 보내지 않음 N"을 덧붙인다. `notion.load`가 없으면 "노션 적재 안 함"으로 쓴다.
4. 대시보드 한 줄: `notion.dashboard.line`을 그대로.
5. 실패 사유와 사용자가 할 일: `failure_reasons`의 문장을 그대로 나열하고, 문장에 적힌 할 일(다시 실행, 노션에서 보기 추가 등)만 옮긴다. `redacted`가 0보다 크면 "계좌번호로 보이는 문장 N개를 가렸습니다"를 덧붙인다.

## 하지 않는 것

- 키 값을 읽거나 출력하는 어떤 명령도 쓰지 않는다: `secret get`, `secret header`, `secret run … -- env`·`printenv`·`sh -c`·`bash -c`·`python`·`node`, `security find-generic-password`, 키체인 조회.
- `secret run`으로 `stock-collect sync` 밖의 명령(다른 하위 명령 포함)에 비밀값을 넘기지 않는다.
- 파일을 만들거나 고치지 않는다. 빌드하지 않는다.
- 매매·주문을 하지 않는다. 주문 관련 명령이나 도구를 부르지 않는다.
- 노션 커넥터(MCP)로 노션에 직접 쓰거나 읽지 않는다. 노션에는 도구만 쓴다.
- `~/.local/state/stock-collect` 아래의 JSONL·상태 파일 내용을 열어 보여 주지 않는다. 건수는 실행 보고에서만 가져온다.
- 보고에 없는 금액·종목·계좌 이름표·페이지 주소를 말하지 않는다.
