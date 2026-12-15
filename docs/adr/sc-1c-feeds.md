# ADR 초안: SC-1c 공시·뉴스·거시 수집 (`stock-collect feeds`)

- 상태: 초안 (SC-1c, 번호 미부여)
- 기준 커밋: `29260dde`
- 관련: ADR 0272 1단계, `sc-1b-toss-collect.md`, `docs/research/R-07-news-sources.md`

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 하위 명령 이름은 `toss`에 맞춰 `feeds`다. 선택지는 `--out-dir <폴더>` 하나다(`=` 붙여 쓰기 허용, 중복·값 없음·알 수 없는 선택지는 사용법 오류) | 사용자 절차를 늘리지 않는다 | 소스별 하위 명령 |
| `stock-collect`가 `sources`를 일반 의존으로 쓴다. HTTP는 모두 `SourceHttpClient`(레지스트리의 호스트 허용 목록, 버킷별 최소 간격 5초, `SourceWait` 대기)로 나가고, 실서버 진입점은 `main.rs`의 `SourceEndpoint::live()` 하나다. arch-check 간선 `stock-collect`에 `sources`를 더했고, 기존 `restricted`(`broker-toss-trade`, `order-execution`, `secrets-keychain`, `store-sqlite`, AI 어댑터)가 전이 의존을 계속 막는다 | 앱과 같은 속도 제한·호스트 규칙·응답 검증을 다시 만들지 않는다 | 수집기 안에서 HTTP를 새로 작성 |
| 공시·뉴스는 `application::CollectFeed`로 돌린다. 저장 포트(`NewsRepository`, `DisclosureRepository`, `CollectedTimes`)는 한 번 실행 동안 메모리에 모으는 구현이고, `SourceStatusRepository`는 출력 폴더의 `source_status.json`(버전 1)에 쓴다. 커서는 저장하지 않고 매번 `FeedCursor::Start`로 시작하며, 중복 판정은 SC-1b와 같은 `state.json` 키 집합(덧붙이기)으로 한다 | 앱의 수집 흐름과 상태 기록을 그대로 쓰고, 상태 파일이 없거나 깨져도 데이터 파일에서 키를 복원한다 | 소스별 커서 파일(깨지면 중복·누락 위험), 앱 DB |
| 소스와 출력 줄 순서: `KindDisclosure`, `DartDisclosureApi`, `DartDisclosureRss`, `Hankyung`, `Maekyung`, `Yonhap`, `BankOfKorea`, `FederalReserve`, `Fred`, `UsTreasury`. 줄 이름은 `DataSource`의 Debug 이름(앱 diagnostics.log `news-feed source={:?}`와 같은 식별자)이고, `use_debug` 규칙 때문에 같은 글자를 내는 완전 대응 함수로 만들며 테스트로 Debug 이름과 같은지 확인한다. 언론사 목록은 앱과 같다(`Edaily`, `SegyeFinance` 제외) | 앱 진단 기록과 줄을 맞대어 볼 수 있다 | 한국어 라벨 |
| Google 뉴스·Yahoo·SEC 추적 소스는 넣지 않는다 | 추적 대상(보유 종목)과 SEC 연락처가 필요하다. 보유 종목은 `toss` 출력에 있고, 연결은 이후 단계에서 정한다 | 추적 대상 없이 호출 |
| KIND는 `StartupCatchUp` 창(500건) RSS를 직접 받아 `explain_kind_rss`로 읽는다. DART는 키가 있으면 OpenDART 목록 API(오늘 KST, 최대 5쪽)만, 없으면 키 없이 받는 DART 오늘 RSS만 쓴다(ADR 0272 표). 키가 있을 때 RSS 줄은 `수집 안 함 DART API로 대신함`, 없을 때 API 줄은 `수집 안 함 키 없음(STOCK_COLLECT_DART_API_KEY)`이다. DART RSS 줄은 `CollectFeed`가 `DartDisclosureApi`로 적는 상태를 `DartDisclosureRss`로 옮겨 적는다 | 공시 레코드에 필요한 회사명·건너뛴 수를 얻는다(앱 피드 구현은 회사명을 넘기지 않고 읽지 못한 항목을 버린다) | 앱 `KindDisclosureFeed`·`DartLatestFeed`를 그대로 사용(회사명 없음, 건너뜀 미표시) |
| 공시 레코드: `source`는 `Kind`/`Dart`(`DisclosureSource` 이름), `id`는 접수번호, `company`는 KIND `author`(없으면 제목), DART API `corp_name`, DART RSS 제목 `(시장)회사 - 보고서명`의 회사 부분, `symbol`은 DART API `stock_code`(없으면 null)다. `published_at`은 KIND·DART RSS 발행 시각을 `+09:00`으로 쓰고, 시각이 없는 DART API는 접수일 `T00:00:00+09:00`을 쓴다. 시각이 없으면 `시각 없음 N`, 회사명을 못 뽑으면 `회사명 없음 N`으로 건너뛰고, 파서가 읽지 못한 항목은 `읽지 못한 항목 N`으로 적는다. DART API와 RSS는 같은 접수번호면 같은 키(`Dart|접수번호`)라 하나로 합쳐진다 | 노션 적재 형식(`notion-load` `parse_jsonl`)을 그대로 통과하고, 재조회 때 키가 바뀌지 않는다 | 수집 시각으로 대체(공시 시각을 왜곡) |
| 뉴스 레코드: `source`는 `NewsSource` 이름, `id`·`url`은 정규화한 URL, 발행 시각이 없으면 `시각 없음`으로 건너뛴다. 검사(`parse_line`)에 걸린 레코드는 `레코드 거부` 실패로 쓰지 않는다 | 같은 기사는 재조회해도 같은 키다 | 제목 해시 |
| 거시는 `macro.jsonl`(로컬 전용)에 `{"kind":"macro_observation","source","series","date","value","unit"}`로 덧붙이고 키는 `source|series|date`다. FRED는 키가 있을 때만 `FredSeries::ALL`을 `UsMacroClient`로 최근 30일 받는다. 미 재무부 금리는 연도별 XML을 해마다 한 번 받아 `TreasuryTenor::ALL` 여덟 만기를 모두 `parse_treasury_yield_xml`로 읽는다. 한 시리즈·만기가 실패하고 다른 것이 답하면 `일부만 받음`을 더하고, FRED 인증 거부는 남은 시리즈를 요청하지 않는다 | 재무부 요청을 만기마다 반복하지 않는다(앱은 만기마다 연도 파일을 다시 받는다) | 노션 적재, 만기별 재요청 |
| 실패 분류: `연결 실패`(Unavailable), `응답 형식`(InvalidResponse), `인증 거부`(InvalidCredential), `설정 없음`, `일부만 받음`, `레코드 거부`, `저장 실패`를 줄마다 모두 `·`로 이어 적는다. DART 두 번째 쪽 이후가 실패하면 받은 쪽은 쓰고 `일부만 받음`과 그 원인을 함께 적으며, 5쪽을 넘는 쪽은 `남은 쪽 N`으로 적는다 | 첫 분류만 남기지 않는다 | 첫 실패만 표시 |
| 모든 출력은 덧붙이기라 실패한 소스가 이전 줄을 지우거나 덮어쓰지 않는다. 데이터 파일의 깨진 줄(UTF-8 아님 포함)은 SC-1b 저장소가 버리고 `손상 복구 N`을 그 파일을 처음 다시 읽은 줄에 적는다. `state.json`이나 `source_status.json`이 깨졌으면 마지막에 `수집 상태: 손상 복구 N` 한 줄을 더한다(정상일 때는 소스 줄만 나온다) | 복구해도 손상을 드러낸다 | 조용히 다시 만들기 |
| 비밀값은 SC-1a `EnvSecretStore`(`feeds_from_env`)로 `STOCK_COLLECT_DART_API_KEY`·`STOCK_COLLECT_FRED_API_KEY`만 읽는다. 키는 `SourceCredential`로만 URL 질의(`crtfc_key`, `api_key`)에 붙고, 오류는 열거형 분류만 남아 URL·키가 출력·파일·오류에 섞이지 않는다. 형식이 맞지 않는 키는 보내지 않고 `인증 거부`로 끝낸다 | 키 노출 경로를 구조로 막는다 | 오류 메시지에 요청 URL 포함 |
| 출력 기본 폴더는 `~/.local/state/stock-collect/feeds`(0700, 파일 0600)이고 `toss`와 같은 규칙으로 저장소 안·`..` 경로를 쓰기 전에 거부한다(종료 코드 6). 같은 폴더의 동시 실행은 `.feeds.lock` 배타 잠금으로 막고 요청 없이 종료 코드 4로 멈춘다 | 실데이터가 저장소에 들어가지 않고 상태 파일이 엇갈리지 않는다 | 잠금 없음 |
| 종료 코드: 모두 성공 0, 일부 줄 실패 9(기존 부분 실패), 수집을 시도한 모든 줄 실패 14(새 번호). 키가 없어 건너뛴 줄은 실패로 세지 않는다 | 기존 체계를 잇는다 | 실패해도 0 |

## 남은 일

- 앱 `RssNewsFeed`는 제목·링크가 비었거나 URL·제목 검사에 걸린 항목을 조용히 버리고, 연합뉴스처럼 주소가 둘인 소스는 한쪽이 실패하면 다른 쪽에서 받은 항목도 함께 버린다. 고치려면 `sources`를 바꿔야 해서 이번 범위에서 빼고, 이 소스들의 `읽지 못한 항목`은 0으로 보인다.
- FRED·재무부 값의 `.`·빈 값은 관측 없음으로 보고 세지 않는다(앱 파서와 같다).
- 거시 값이 나중에 고쳐져도 같은 키라 덧붙이지 않는다(처음 받은 값 유지).
- KIND와 DART에 같은 공시가 둘 다 있으면 출처가 달라 두 줄이 된다. 대응(`kind_dart_receipt_correspondence`)은 노션 적재 단계(SC-2)에서 정한다.
- `source_status.json`의 `Unavailable` 재시도 시각은 저장하지 않는다.
