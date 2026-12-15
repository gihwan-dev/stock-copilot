# ADR 초안: SC-1c 공시·뉴스·거시 수집 (`stock-collect feeds`)

- 상태: 초안 (SC-1c, 번호 미부여)
- 기준 커밋: `29260dde`
- 관련: ADR 0272 1단계, `sc-1b-toss-collect.md`, `docs/research/R-07-news-sources.md`

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| 하위 명령 이름은 `toss`에 맞춰 `feeds`다. 선택지는 `--out-dir <폴더>` 하나다(`=` 붙여 쓰기 허용, 중복·값 없음·알 수 없는 선택지는 사용법 오류) | 사용자 절차를 늘리지 않는다 | 소스별 하위 명령 |
| `stock-collect`가 `sources`를 일반 의존으로 쓴다. HTTP는 모두 `SourceHttpClient`(레지스트리의 호스트 허용 목록, 버킷별 최소 간격 5초, `SourceWait` 대기)로 나가고, 실서버 진입점은 `main.rs`의 `SourceEndpoint::live()` 하나다. arch-check 간선 `stock-collect`에 `sources`를 더했고, 기존 `restricted`(`broker-toss-trade`, `order-execution`, `secrets-keychain`, `store-sqlite`, AI 어댑터)가 전이 의존을 계속 막는다 | 앱과 같은 속도 제한·호스트 규칙·응답 검증을 다시 만들지 않는다 | 수집기 안에서 HTTP를 새로 작성 |
| 공시·뉴스는 `application::CollectFeed`로 돌린다. 저장 포트(`NewsRepository`, `DisclosureRepository`, `CollectedTimes`)는 한 번 실행 동안 메모리에 모으는 구현이다. `CollectFeed`에는 아무것도 적지 않는 상태 저장소를 주고, 출력 폴더의 `source_status.json`(버전 1)은 줄의 최종 결과로 직접 적는다(아래 상태 기준). 커서는 저장하지 않고 매번 `FeedCursor::Start`로 시작하며, 중복 판정은 SC-1b와 같은 `state.json` 키 집합(덧붙이기)으로 한다 | 앱의 수집 흐름과 상태 기록을 그대로 쓰고, 상태 파일이 없거나 깨져도 데이터 파일에서 키를 복원한다 | 소스별 커서 파일(깨지면 중복·누락 위험), 앱 DB |
| 소스와 출력 줄 순서: `KindDisclosure`, `DartDisclosureApi`, `DartDisclosureRss`, `Hankyung`, `Maekyung`, `Yonhap`, `BankOfKorea`, `FederalReserve`, `Fred`, `UsTreasury`. 줄 이름은 `DataSource`의 Debug 이름(앱 diagnostics.log `news-feed source={:?}`와 같은 식별자)이고, `use_debug` 규칙 때문에 같은 글자를 내는 완전 대응 함수로 만들며 테스트로 Debug 이름과 같은지 확인한다. 언론사 목록은 앱과 같다(`Edaily`, `SegyeFinance` 제외) | 앱 진단 기록과 줄을 맞대어 볼 수 있다 | 한국어 라벨 |
| Google 뉴스·Yahoo·SEC 추적 소스는 넣지 않는다 | 추적 대상(보유 종목)과 SEC 연락처가 필요하다. 보유 종목은 `toss` 출력에 있고, 연결은 이후 단계에서 정한다 | 추적 대상 없이 호출 |
| 한국은행 ECOS 거시 시리즈(`sources::ecos_series`)는 넣지 않는다 | ADR 0272 비밀값 표에 ECOS 키가 없어 수집기가 읽을 환경 변수가 정해져 있지 않다 | ECOS 키 환경 변수를 이번에 새로 정의 |
| KIND는 `StartupCatchUp` 창(500건) RSS를 직접 받아 `explain_kind_rss`로 읽는다. DART는 키가 있으면 OpenDART 목록 API를 먼저 쓰고, 키가 없거나 API 줄에 가져오기 실패(인증 거부·`010`·`020`·5xx·연결 실패·요청 한도·일부만 받음·내부 오류)가 하나라도 있으면 같은 실행에서 키 없이 받는 DART 오늘 RSS를 받는다(ADR 0272 표). API가 성공하면 RSS 줄은 `수집 안 함 DART API로 대신함`, API 실패로 RSS를 받았으면 RSS 줄은 실제 결과 뒤에 `DART API 실패로 대신 수집`을 붙이고, 키가 없으면 API 줄은 `수집 안 함 키 없음(STOCK_COLLECT_DART_API_KEY)`이다 | 공시 레코드에 필요한 회사명·건너뛴 수를 얻고, API가 막혀도 오늘 공시를 놓치지 않는다. 줄 문구는 실제로 한 일만 적는다 | 앱 `KindDisclosureFeed`·`DartLatestFeed`를 그대로 사용(회사명 없음, 건너뜀 미표시), API 실패 때 RSS 생략 |
| DART RSS는 `sources::DartRssClient::fetch_today`를 쓰지 않고 같은 규칙으로 직접 읽는다: 빈 제목·빈 링크를 먼저 거르고, 링크 질의의 `rcpNo`를 `#` 앞까지·이름 대소문자 무시·값 앞뒤 공백 제거로 뽑아 `DartReceiptNo`·`NormalizedUrl`·`UntrustedText` 검사를 거친다(원본 `parse_dart_rss_item`·`extract_query_param`과 같다) | `fetch_today`는 `Vec<CollectedObservation>`만 돌려주고 읽지 못한 항목을 조용히 버려 `읽지 못한 항목 N`을 셀 수 없고, 회사명도 넘기지 않는다. 원본 함수는 공개돼 있지 않고 `sources`는 이번 범위에서 고치지 않는다 | `DartRssClient` 재사용(건너뛴 수·회사명 잃음) |
| 공시 레코드: `source`는 `Kind`/`Dart`(`DisclosureSource` 이름), `id`는 접수번호, `company`는 KIND `author`(없으면 제목), DART API `corp_name`, DART RSS 제목 `(시장)회사 - 보고서명`의 회사 부분, `symbol`은 DART API `stock_code`(없으면 null)다. `published_at`은 KIND·DART RSS 발행 시각을 `+09:00`으로 쓰고, 시각이 없는 DART API는 접수일 `T00:00:00+09:00`을 쓴다. 이 `00:00`은 실제 공시 시각이 아니다(노션 적재 검사 `RecordInstant`가 `T` 시각을 반드시 요구해 날짜만 쓸 수 없다). 날짜만 받는 형식은 SC-2b에서 정한다. 시각이 없으면 `시각 없음 N`, 회사명을 못 뽑으면 `회사명 없음 N`으로 건너뛰고, 파서가 읽지 못한 항목은 `읽지 못한 항목 N`으로 적는다. DART API와 RSS는 같은 접수번호면 같은 키(`Dart|접수번호`)라 하나로 합쳐진다 | 노션 적재 형식(`notion-load` `parse_jsonl`)을 그대로 통과하고, 재조회 때 키가 바뀌지 않는다 | 수집 시각으로 대체(공시 시각을 왜곡) |
| 뉴스 레코드: `source`는 `NewsSource` 이름, `id`·`url`은 정규화한 URL, 발행 시각이 없으면 `시각 없음`으로 건너뛴다. 검사(`parse_line`)에 걸린 레코드는 `레코드 거부` 실패로 쓰지 않는다 | 같은 기사는 재조회해도 같은 키다 | 제목 해시 |
| 노션 글자 한도(2000자): 공시·뉴스 제목과 공시 회사명이 2000자를 넘으면 문자 경계에서 2000자로 잘라 저장하고 `잘림 N`으로 적는다(실패·종료 9 아님). 주소는 자르면 다른 주소가 되고 `id`이기도 해서 2000자를 넘으면 건너뛰고 `주소 김 N`으로 적는다 | 같은 항목이 매 실행 `레코드 거부`로 다시 실패하지 않는다. 자른 제목은 매번 같게 잘려 키가 바뀌지 않는다 | 거부(매번 실패), 주소 자르기 |
| 거시는 `macro.jsonl`(로컬 전용)에 `{"kind":"macro_observation","source","series","date","value","unit"}`로 덧붙이고 키는 `source|series|date`다. FRED는 키가 있을 때만 `FredSeries::ALL`을 `UsMacroClient`로 최근 30일 받는다. 미 재무부 금리는 연도별 XML을 해마다 한 번 받아 `TreasuryTenor::ALL` 여덟 만기를 모두 `parse_treasury_yield_xml`로 읽는다. 한 시리즈·만기가 실패하고 다른 것이 답하면 `일부만 받음`을 더하고, FRED 인증 거부는 남은 시리즈를 요청하지 않는다 | 재무부 요청을 만기마다 반복하지 않는다(앱은 만기마다 연도 파일을 다시 받는다) | 노션 적재, 만기별 재요청 |
| 실패 분류: `연결 실패`(Unavailable), `응답 형식`(InvalidResponse), `인증 거부`(InvalidCredential), `요청 한도`, `일부만 받음`, `내부 오류`, `상한 도달 가능 누락`, `레코드 거부`, `저장 실패`를 줄마다 모두 `·`로 이어 적는다. DART 두 번째 쪽 이후가 실패하거나 `013`(자료 없음)인데 `total_page`가 남았으면 받은 쪽은 쓰고 `일부만 받음`(실패면 그 원인도)을 적는다. DART API는 쪽 상한을 두지 않고 한 날의 모든 쪽을 소스 대기 예산 안에서 받으며, 예산 때문에 다 받지 못한 날이 있으면 `요청 한도`·`일부만 받음`이다. KIND는 응답 항목 수가 `StartupCatchUp` 페이지 크기(500)에 닿으면 그 뒤 항목이 잘렸을 수 있어 `상한 도달 가능 누락`(부분 실패, 종료 9)으로 적는다(`sources`를 고치지 않고 할 수 있는 범위다). 수집기 안에서 생길 수 없는 경우(엔트리 종류가 파일과 다름, 키를 주었는데 `NotConfigured`, 상수 시리즈 이름 검사 실패, 메모리 저장소 오류)는 `레코드 거부`·`응답 형식`으로 바꾸지 않고 `내부 오류`로 적는다. 이전 초안의 `설정 없음`은 키를 준 뒤에만 나올 수 있어 `내부 오류`로 합쳤다(키가 없을 때는 실패가 아니라 `수집 안 함 키 없음`이다) | 첫 분류만 남기지 않고, 원인을 다른 분류로 감추지 않는다 | 첫 실패만 표시, 도달 불가 경로를 가까운 분류로 표시 |
| 시간 예산: 한 번 돌고 끝나는 CLI라 응답 하나의 `Retry-After`(최대 24시간)가 실행 전체와 `.feeds.lock`을 잡지 않게, 소스마다 대기 예산 `60초 + 5초 × 계획 요청 수`를 둔다(KIND 1, DART API 조회일 수 × 30쪽(하루 3000건 가정), DART RSS 1, 언론사는 주소 수, FRED 8, 재무부 연도 수). 근거: 버킷 최소 간격 5초로 계획한 요청을 모두 보내는 시간에, 짧은 `Retry-After`(1분 이내)를 한 번 견딜 여유를 더했다. `sources`가 부르는 `SourceWait`를 감싸 누적 대기가 예산을 넘는 순간 그 소스의 남은 작업을 멈추고 `요청 한도`(상태 파일에는 `unavailable`)로 끝낸 뒤 다음 소스로 넘어간다. 멈추기 전에 받은 결과와 실패 분류는 남긴다. 소스끼리 버킷을 공유하지 않고(실행마다 새 클라이언트), 다음 소스는 예산을 새로 받는다 | 예약 실행이 앞 실행의 잠금 때문에 종료 4로 끝나지 않는다. 예산 합(기본 실행 645초)이 실행 시간의 상한이다 | `sources`의 대기 상한 변경(범위 밖), 예산 없이 대기 |
| 공백 메우기: DART API는 날짜 범위 조회가 되므로, 기준일부터 오늘까지 하루씩(`bgn_de = end_de`, 그날의 모든 쪽) 최근 날짜부터 조회한다. 기준일은 DART API 자신이 모든 날·모든 쪽을 받고 저장까지 끝낸 마지막 실행의 시작일(`source_status.json`의 `DartDisclosureApi` 마지막 성공, KST)이다. DART RSS의 성공(API 실패 대체, 자료 없음 포함)은 기준일에 쓰지 않는다. 상한은 7일이고, 기준일이 그보다 오래됐으면 API 줄에 `이전 날 공백 가능`을 붙인다. API 기록이 없으면(상태 파일이 없거나 깨짐, 키 없이 RSS만 돌다 키를 넣음) `disclosure.jsonl`의 같은 출처(`Dart`) 레코드 중 가장 늦은 `published_at` 날을 기준일로 쓴다. 그것도 없는데 출력 폴더에 지난 실행 흔적(`state.json`·데이터 파일)이 있으면 오늘만 조회하고 KIND·DART API 줄 모두에 `이전 날 공백 가능`을 붙이며, 흔적도 없으면(첫 실행) 오늘만 조회하고 표시하지 않는다. KIND와 DART RSS는 오늘 것만 주므로 메울 수 없어, 같은 방식으로 구한 지난 성공일(KIND는 자기 기록 또는 `Kind` 레코드, DART RSS는 API·RSS 중 늦은 날 또는 `Dart` 레코드)이 오늘보다 이전이면 그 줄에 `이전 날 공백 가능`을 붙인다 | 마지막 실행 뒤~자정 사이 공시를 다음 날 실행이 메우고, 대체 수집이나 저장 실패가 기준일을 앞당겨 날을 영구히 빠뜨리지 않는다. 메울 수 없는 공백은 드러낸다 | 오늘만 조회(자정 전 공백 누락), 상한 없는 조회, API·RSS 중 늦은 성공일을 기준일로 사용(대체 수집이 못 받은 날을 건너뜀) |
| 상태 기준: 상태는 모든 줄을 저장한 뒤에 적고, 시각은 줄이 끝난 시각이 아니라 실행 시작 시각이다(자정을 넘긴 실행이 기준일을 하루 당기지 않는다). 줄에 가져오기 실패(`연결 실패`·`응답 형식`·`인증 거부`·`요청 한도`·`일부만 받음`·`상한 도달 가능 누락`·`내부 오류`)가 하나라도 있으면 `Failed`(받은 첫 오류, 없으면 `Unavailable`), 키가 없으면 `not_configured`, 레코드가 있으면 `healthy`, 없으면 `no_data`로 적는다. `저장 실패`한 줄은 상태를 적지 않아 이전 값(마지막 성공 포함)이 그대로 남고, 다음 실행이 그날부터 다시 메운다. 저장 실패한 줄은 새 항목·건너뜀 대신 `받음 N, 건너뜀 M`(받은 레코드 수와 레코드 단계에서 건너뛴 수)을 출력한다. `레코드 거부`는 소스 건강 상태가 아니라 상태에 반영하지 않는다. FRED·재무부·DART가 같은 기준이다 | 일부만 받았거나 저장하지 못한 소스를 `healthy`로 적지 않아, 마지막 성공일이 공백 메우기 기준으로 맞다 | `CollectFeed`가 적는 상태(일부만 받아도 `healthy`), 저장 전 기록 |
| 모든 출력은 덧붙이기라 실패한 소스가 이전 줄을 지우거나 덮어쓰지 않는다. 데이터 파일의 깨진 줄(UTF-8 아님 포함)은 SC-1b 저장소가 버리고 `손상 복구 N`을 그 파일을 처음 다시 읽은 줄에 적는다. `state.json`이나 `source_status.json`이 깨졌으면 마지막에 `수집 상태: 손상 복구 N` 한 줄을 더한다(정상일 때는 소스 줄만 나온다) | 복구해도 손상을 드러낸다 | 조용히 다시 만들기 |
| 비밀값은 SC-1a `EnvSecretStore`(`feeds_from_env`)로 `STOCK_COLLECT_DART_API_KEY`·`STOCK_COLLECT_FRED_API_KEY`만 읽는다. 키는 `SourceCredential`로만 URL 질의(`crtfc_key`, `api_key`)에 붙고, 오류는 열거형 분류만 남아 URL·키가 출력·파일·오류에 섞이지 않는다. 형식이 맞지 않는 키는 보내지 않고 `인증 거부`로 끝낸다 | 키 노출 경로를 구조로 막는다 | 오류 메시지에 요청 URL 포함 |
| 출력 기본 폴더는 `~/.local/state/stock-collect/feeds`(0700, 파일 0600)이고 `toss`와 같은 규칙으로 저장소 안·`..` 경로를 쓰기 전에 거부한다(종료 코드 6). 같은 폴더의 동시 실행은 `.feeds.lock` 배타 잠금으로 막고 요청 없이 종료 코드 4로 멈춘다 | 실데이터가 저장소에 들어가지 않고 상태 파일이 엇갈리지 않는다 | 잠금 없음 |
| 종료 코드: 모두 성공 0, 일부 줄 실패 9(기존 부분 실패), 수집을 시도한 모든 줄 실패 14(새 번호). 키가 없어 건너뛴 줄은 실패로 세지 않는다 | 기존 체계를 잇는다 | 실패해도 0 |

## 앱과의 차이

- 앱은 DART 오늘 RSS를 KIND가 실패했을 때의 대체로만 쓴다. 그 건수는 `KindDisclosure` 줄의 `stored=`에 섞이고 `DartDisclosureRss` 상태 기록은 남지 않는다.
- 수집기는 DART RSS를 DART API의 대체(키 없음 또는 API 실패)로 쓰고, 건수와 상태를 `DartDisclosureRss` 줄과 `source_status.json`에 따로 적는다. KIND 실패는 DART RSS를 부르지 않는다(KIND 줄의 실패로 드러난다).
- 앱 진단 기록과 수집기 줄을 맞대어 볼 때 이 차이 때문에 DART RSS 건수가 다른 줄에 나타난다.

## 남은 일

- 앱 `RssNewsFeed`는 제목·링크가 비었거나 URL·제목 검사에 걸린 항목을 조용히 버리고, 연합뉴스처럼 주소가 둘인 소스는 한쪽이 실패하면 다른 쪽에서 받은 항목도 함께 버린다. 고치려면 `sources`를 바꿔야 해서 이번 범위에서 빼고, 이 소스들의 `읽지 못한 항목`은 0으로 보인다.
- FRED·재무부 값의 `.`·빈 값은 관측 없음으로 보고 세지 않는다(앱 파서와 같다).
- 거시 값이 나중에 고쳐져도 같은 키라 덧붙이지 않는다(처음 받은 값 유지).
- KIND와 DART에 같은 공시가 둘 다 있으면 출처가 달라 두 줄이 된다. 대응(`kind_dart_receipt_correspondence`)은 노션 적재 단계(SC-2)에서 정한다.
- `source_status.json`의 `Unavailable` 재시도 시각은 저장하지 않는다.
