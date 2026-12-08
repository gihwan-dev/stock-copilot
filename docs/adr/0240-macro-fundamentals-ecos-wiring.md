# ADR 0240: 거시(`UsTreasury`·`Fred`)·재무(`DartFundamentals`) 실배선, 한국은행 `ECOS` 선택 키 조립, `Ports.news_feeds` 유지 결정

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 항목 84 PR-5 구현 과제 지시
- 관련 작업: `gihwan-dev/gap-pr5`, 전수 점검 1회차 항목 #5(`ECOS`), 항목 #10(거시·재무 실배선), 항목 #3.1-11(`Ports.news_feeds`), ADR 0215, ADR 0216
- 반영한 코드: `crates/domain/src/macro_regime.rs`(`monthly_macro_factor_z_score`), `crates/application/src/macro_series.rs`(`MacroSource::BokEcos`), `crates/application/src/research_inputs.rs`(`ECOS_403Y001_T`), `crates/application/src/secret_port.rs`(`OptionalMacroSecret::BokEcosApiKey`, `OptionalSecretStore`), `crates/adapters/secrets-keychain/src/{profile.rs,store.rs}`, `crates/adapters/sources/src/ecos_series.rs`(`EcosSeries`, `EcosMacroClient`, `build_ecos_statistic_url`, `parse_ecos_statistic_search_json`, `check_ecos_key`), `crates/mcp-server/src/catalog/market.rs`, `fixtures/mcp/tools_list.json`, `apps/desktop/src-tauri/src/{mcp_market.rs,broker_link.rs,remembered_fundamentals.rs,ipc/news_settings.rs,main.rs}`, `apps/desktop/src/{shared/ds/Stack.tsx,shared/ipc/news-schema.ts,features/settings-news/**}`, `harness/screen-audit/settings-data.mjs`

## 맥락

1. `apps/desktop/src-tauri/src/main.rs`에 `ProductMacroSeries`와 `ProductFundamentals`가 이미 존재했으나, (a) `BrokerMarketTools`(`mcp_market.rs`)가 `MacroSeries`를 주입받지 않아 MCP `get_market_overview`에서 미국채 2Y/10Y가 항상 `not_provided`로 빠졌고, (b) `ProductMacroSeries`와 `ProductFundamentals`가 설정의 소스 토글(`NewsDataSettings`)·소스 상태 기록(`SourceStatusRepository`)·`DartUsageMeter` 일일 호출 계측과 연결되지 않았으며, (c) 로컬 HTTP 서버를 거치는 끝단 검증이 빠져 있었다.
2. ADR 0215에서 선택한 한국은행 `ECOS` 선택 키 경로가 `sources`·키체인·설정 > 뉴스·데이터 화면·`ProductMacroSeries` 어디에도 조립되지 않은 상태였다.
3. `apps/desktop/src-tauri/src/ports.rs`의 `Ports.news_feeds: Vec<Arc<P::NewsFeed>>`와 `UnavailableFeed`는 실제 수집이 `CollectorFeeds`로 옮겨간 뒤 런타임에서 참조되지 않는 필드다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `BrokerMarketTools`에 `ToolMacroSource`와 `with_macro_series`를 두고, `main.rs`에서 공유 `ProductMacroSeries`를 `product_ai`·`product_ports`·관리 상태(`market_tools`)에 모두 연결한다. `read_overview`는 `UST_2Y`·`UST_10Y`를 조회하고, 증권사 개요에 누락된 국고채 3년(`ECOS_817Y002_01020000`)·10년(`ECOS_817Y002_01021000`)·원/달러 환율(`ECOS_731Y001_0000001`)도 ECOS에서 보조 공급한다. `application::read_macro_factors`는 5년 월별 한국 수출 지수(`ECOS_403Y001_T`)를 `domain::monthly_macro_factor_z_score`로 계산해 `kr_exports`에 반영하며, 토글 꺼짐·미설정·오류 시 값을 합성하지 않고 비워 둔다 | `mcp-server/src/catalog/market.rs`의 `render_overview`와 `domain::evaluate_portfolio_macro_fit`의 기존 계약을 깨지 않고 미국채·ECOS 끝단 소비가 완결된다(`RV-15`) | 미국채·ECOS 실패 시 기본값·0으로 채우기(허위 수치 금지), `BrokerMarketTools` 내부에서 별도 HTTP 클라이언트 중복 생성 |
| `ProductMacroSeries`와 `ProductFundamentals`가 호출 전에 `NewsDataSettingsRepository`의 소스 스위치를 확인해 `Off`이면 네트워크 요청 없이 `NotConfigured`를 반환하고, DB·키체인·클라이언트 초기화 오류는 삼키지 않고 fail-closed(`Err`)로 전파한다. `RememberedFundamentals`에 `FundamentalsGate`와 `clear()`를 두어 `DartFundamentals` 스위치가 꺼지거나 `ProductDataCare::wipe` 실행 시 캐시된 재무 수치를 즉시 무효화한다. `ProductFundamentals`는 `collector_sources`와 동일한 `SourceHttpClient`(OpenDART 5초 레이트 리미터 + `DartUsageMeter`)를 공유하고, `ProductMacroSeries`는 단일 `EcosMacroClient`(`with_api_key`)로 초당 1건 제한과 HTTP 연결 풀을 공유한다 | 사용자가 끈 소스나 삭제된 데이터가 캐시나 DB 오류를 통해 새어 나가지 않고, DART·ECOS 호출 제한과 일일 한도 계측이 단일 인스턴스로 일관되게 작동한다 | 설정 로드 오류 시 fail-open(`true`), 키체인 오류를 `NotConfigured`로 삼키기, 호출마다 `EcosMacroClient`·`SourceHttpClient` 재생성 |
| 한국은행 ECOS 비밀 키는 기존 `SecretKey` 열거형을 건드리지 않고 `application::OptionalMacroSecret::BokEcosApiKey`와 `application::OptionalSecretStore`로 분리해 `KeychainSecretStore`가 같은 `KeychainProfile` 아래 계정 이름 `bok.ecos-api-key`로 저장·조회·삭제하도록 구현한다. `ProductDataCare::wipe`도 `remove_optional`을 호출한다 | 작업 공간이 `wildcard_enum_match_arm`을 `forbid`로 두어 기존 `crates/adapters/broker-toss/tests/*.rs` 16개 파일과 `crates/application/tests/ports_a02.rs`가 `SecretKey`를 포괄 매치한다. `SecretKey`에 변형을 추가하면 대규모 기존 테스트 수정(`xtask test-diff`)이 강제되지만, 별도 포트 `OptionalSecretStore`로 분리하면 동일한 OS 키체인 보호와 삭제 보장을 얻으면서 `test-diff` 0건을 유지할 수 있다 | `SecretKey::EcosApiKey` 추가로 기존 테스트 17개 이상 수정 |
| `crates/adapters/sources/src/ecos_series.rs`에 `EcosMacroClient`와 `check_ecos_key`를 두고, 허용 호스트를 `ecos.bok.or.kr`로 고정하며 키 문자 검증·초당 1건 이하 직렬 호출·월별 `(연, 월)` 기간 필터·`Debug` 비노출·진단 호스트 전용 기록(`DataSource::BankOfKorea`)을 강제한다. 설정 > 뉴스·데이터에는 기존 `BankOfKorea` 토글을 재사용하고 선택 키 카드(`KeysCard`)와 `UiOptionalKey::Ecos`·`UiKeys.ecos`·`UiKeyChecks.ecos`를 추가해 저장·상태 조회·실시간 연결 점검을 연결한다 | R-17·ADR 0215의 ECOS 보안 규칙(`SEC-1`)을 지키면서 `DataSource::all()`(18개)·`SOURCES`(14개)·`HttpDataSource::ALL`(17개) 길이 단언 기존 테스트(`test-diff`)를 건드리지 않고 한국은행 ECOS 선택 키와 거시 시계열을 끝까지 연결한다 | `DataSource::BokEcos`·`HttpDataSource::BokEcos` 추가로 기존 길이 단언 테스트 연쇄 수정, ECOS 키 평문 URL 로깅 |
| 미참조 필드 `Ports.news_feeds` / `PortTypes::NewsFeed` / `UnavailableFeed`는 이번 PR에서 제거하지 않고 유지한다 | `apps/desktop/src-tauri/src/tests/support.rs`와 `apps/desktop/src-tauri/src/main.rs`의 기존 테스트 모듈 2곳(`4565..4636`, `5824..6045`)이 `Ports { news_feeds: Vec::new(), .. }`와 `type NewsFeed = UnavailableFeed`를 직접 고정하고 있어 제거 시 `xtask test-diff`(`support-modified`) 승인 묶음(`harness/test-diff/bundles/`)이 필수다. 후속 정리 시 단일 승인 묶음으로 분리 제거한다 | 승인 묶음 없이 기존 테스트 지원 코드 수정 |

## 검증

- `crates/domain/tests/monthly_macro_z_score.rs` 및 `crates/application/tests/research_inputs_ecos.rs`: 월별 한국 수출 지수(`ECOS_403Y001_T`) YoY Z-점수 계산과 미설정·빈 데이터 시 `None` 폴백을 검증한다.
- `crates/adapters/secrets-keychain/tests/ecos_secret.rs`: `OptionalSecretStore`의 `bok.ecos-api-key` 저장·조회·삭제·오류 매핑과 기존 `DartApiKey`/`FredApiKey` 격리를 검증한다.
- `crates/adapters/sources/tests/ecos_series.rs`: ECOS 일별·월별 URL 생성, 잘못된 키 거부, 월중 조회 시 당월 보존 파싱, JSON 응답 파싱(`INFO-200`/`INFO-100`/`ERROR-600`), 키 미설정 시 0요청, `with_api_key` 공유 초당 1건 페이서, 로컬 HTTP 서버 실통신·진단 비노출, `check_ecos_key` 판정을 검증한다.
- `crates/mcp-server/tests/market_overview_treasury.rs`: 미국채 2Y/10Y 공급 시 `indicators` 노출과 `not_provided` 해제를 검증한다.
- `apps/desktop/src-tauri/src/mcp_market/macro_tests.rs`: `BrokerMarketTools::with_macro_series`가 미국채 2Y/10Y와 누락된 국고채 3년·10년·원/달러 환율을 채우고, 미설정 시 가짜 값을 만들지 않음을 검증한다.
- `apps/desktop/src-tauri/src/ipc/news_settings/ecos_tests.rs`: `UiOptionalKey::Ecos` 저장·공백 거부·`check_ecos` 독립 결과 기록·직렬화 비노출을 검증한다.
- `apps/desktop/src-tauri/src/main.rs`(`pr5_live_sources_tests`): `ProductMacroSeries`(`UsTreasury`·`Fred`·`Ecos`), `BrokerMarketTools::market_overview()`(로컬 HTTP 서버 미국채 2Y/10Y 및 ECOS 국고채·환율 실통신), `ProductFundamentals`+`RememberedFundamentals`(캐시 적중 후 스위치 `Off` 즉시 무효화·`DartUsageMeter` 계측), DB·키체인 오류 fail-closed 전파, `prepare_collector`의 `SourceHttpClient` 단일 공유를 검증한다.
- `apps/desktop/tests/pr5-ecos-key.test.mjs`: 설정 > 뉴스·데이터 화면에서 한국은행 ECOS 키 입력·저장·연결 점검·`role="status"`/`aria-live="polite"`·DOM 및 쿼리 캐시 비노출을 검증한다.

## 남은 한계

- `Ports.news_feeds`와 `UnavailableFeed`는 기존 Rust 테스트 지원 코드 보호(`test-diff`)를 위해 남겨 두었으며, 별도 `test-diff` 승인 묶음이 준비된 정리 PR에서 제거한다.
- `LoadedSettings` / `UiSettingsView`(접힌 고급 요약 카드)는 6개 기존 테스트의 구조체 리터럴 보호를 위해 변경하지 않았으며, ECOS 키의 등록·상태·점검은 설정 > 뉴스·데이터 화면(`get_news_settings` / `set_optional_key` / `check_optional_key`)에서 제공한다.
