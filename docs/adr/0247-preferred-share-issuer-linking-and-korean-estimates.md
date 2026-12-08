# ADR 0247: 한국 우선주 발행 본주 뉴스·공시 연결 및 확률 추정 논거 한국어 출력 고정

- 상태: 확정
- 날짜: 2026-12-08
- 관련 작업: 항목 137 (우선주 본주 뉴스·DART 공시 연결 누락 및 추정 논거 한국어 출력 고정)

## 배경

1. 실사용 환경에서 사용자가 본주(`현대차` `005380`) 없이 한국 우선주(`현대차2우B` `005387`)만 보유할 때 뉴스와 공시가 모두 비어 `search_news`·`get_disclosures`가 빈 배열을 반환했다.
   - `TrackedTargets::tracked()`와 `match_names()`(`apps/desktop/src-tauri/src/news_tracking.rs`)는 추적 종목의 공식 종목명(`현대차2우B`), 종목코드(`005387`), 저장된 별칭(`StockAlias`)만 등록해 언론 기사·Google News·KIND 공시에 주로 등장하는 발행 본주명(`현대차`)을 찾지 못했다.
   - OpenDART `CORPCODE.xml`과 `list.json`은 발행 법인당 본주 종목코드(`005380`) 하나만 내려주므로 `DartCorpCodeMap::corp_code_for_symbol("005387")`이 `None`을 반환해 우선주의 OpenDART 공시 귀속과 재무제표 조회가 누락됐다. 특히 OpenDART 공시 제목은 `현대자동차 - ...`처럼 법인 정식 명칭을 쓰고 `stock_code`로 `005380`을 주므로, 단순 종목명(`현대차`) 매칭만으로는 DART 공시가 우선주로 연결되지 않았다.
   - `StockMatcher`(`crates/adapters/sources/src/stock_matching.rs`)의 `MatchCollector`는 이미 매칭된 구간 `(start, end)`과 겹치는 항목을 무조건 건너뛰어, 본주(`005380`)와 우선주(`005387`)를 함께 보유할 때 같은 발행사명(`현대차`)이 두 종목 중 하나에만 연결되는 충돌이 있었다.
2. 확률 추정 프롬프트(`crates/application/src/single_estimate.rs`)는 한국어로 작성됐지만 MCP 도구 `submit_estimate` 설명이 영문이고 뉴스·공시가 비어 있을 때 AI 모델이 `rationale`과 `counterargument`를 영문으로 제출하는 사례가 발생했다.

## 결정

### 1. KRX 우선주 → 발행 본주 단일 해석기(`domain::preferred_share`) 도입

- `crates/domain/src/preferred_share.rs`에 한국 시장(`KnownMarket::Kr`), 주식 유형(`ExcludedSecurityType::Stock`), 비보통주(`CommonShare::Other`)를 대상으로 발행 본주(`CommonShare::Common`, 비-`Delisted`)를 확정하는 순수 도메인 해석기(`IssuerStem`, `preferred_issuer_stems`, `resolve_korean_parent_common_share`, `korean_preferred_parent_map`)를 둔다. 어댑터(`crates/adapters/sources`)와 데스크톱 앱 비-조립 모듈(`apps/desktop/src-tauri/src/holdings_link.rs`)이 모두 `domain`의 순수 함수를 호출하도록 해 `arch-check`의 `adapter-construction` 경계를 지킨다.
- 우선주 접미사(`우`, `우B`, `우(전환)`, `1우`~`9우`, `2우B`, `4우(전환)`, `(신형)`, `(구형)` 및 앞 공백)를 정규화해 2글자 이상 발행사 어간을 뽑고, 실제 마스터에 등록된 `CommonShare::Common` 종목 가운데 다음 규칙으로 유일하게 확정될 때만 연결한다.
  - 어간 일치 후보 중 KRX 6자리 코드 앞 5자리(`00538x` → `005380`)가 일치하는 보통주가 정확히 1개이면 확정한다.
  - 앞 5자리를 다른 보통주가 이미 점유하고 있거나, 2글자 이하 짧은 어간이 5자리 접두 일치 없이 이름만 같거나, 후보가 2개 이상 모호하면 `None`으로 거절해 오매칭을 막는다.
- `InstrumentDirectory`(`apps/desktop/src-tauri/src/holdings_link.rs`)는 `replace()` 시점에 `preferred_parents` 매핑과 세대 번호(`generation`)를 함께 갱신한다.

### 2. 뉴스·KIND·OpenDART 공시·재무 연결 및 상장주식수 안전 분리

- **뉴스·Google News·KIND**: `news_tracking.rs`의 `aliases_of`와 `match_names`가 확정된 본주의 종목명(2글자 이하면 `SHORT_NAME_CHARS` 기준 `MatchNameClarity::NeedsContext` 유지)과 6자리 본주 코드를 우선주 별칭으로 함께 등록한다. `StockMatcher::MatchCollector`는 서로 다른 겹침 구간(`LG이노텍` 안의 `LG`)은 계속 차단하되 정확히 같은 구간 `(start, end)`을 공유하는 여러 종목(본주+우선주 동시 보유)은 모두 매칭한다.
- **OpenDART `DartCorpCodeMap`과 `share_count` 안전 분리**:
  - `DartCorpCodeMap`에 `with_preferred_shares_from_master(&MasterInstrumentFacts)`, `direct_corp_code_for_symbol`, `preferred_symbols_for_corp_code`를 추가한다. `corp_code_for_symbol`은 직접 매핑 뒤에 우선주 본주 매핑을 조회하고, `merge_updates` 뒤에도 `preferred_to_parent`로 일관되게 재구성한다.
  - `DartFundamentalsClient::fetch_statements_with_scope`·`statements`는 발행 법인의 재무제표를 공유하므로 `corp_code_for_symbol`을 쓴다. 반면 `fetch_share_count`는 OpenDART `stockTotqySttus.json`의 `"보통주"` 주식수를 반환하므로 우선주 주가와 보통주 주식수가 섞여 시가총액·PER·PBR이 왜곡되지 않도록 `direct_corp_code_for_symbol`만 사용해 우선주에는 `DataAvailability::NoData`를 반환한다.
  - `CorpNameCodeResolver::supplement_with_dart`(`crates/adapters/sources/src/kind_disclosures.rs`)도 법인명 단일 해석 모호성을 막기 위해 `direct_corp_code_for_symbol`만 사용한다.
  - `ProductFundamentals`(`apps/desktop/src-tauri/src/main.rs`)는 `InstrumentDirectory` 세대 번호별로 `DartCorpCodeMap`에 `with_preferred_shares_from_master`를 캐시 적용한다.
- **OpenDART 공시 귀속 및 조회**:
  - `DartLatestFeed::with_corp_map`은 `entry.corp_code()`에 연결된 우선주 코드도 `NewsLinkHints`에 함께 기록한다.
  - `LinkingTimes::with_parent_links`와 `relink_recent_with_parents`(`apps/desktop/src-tauri/src/collected_links.rs`), `AppFeedRunner`(`apps/desktop/src-tauri/src/platform/collector.rs`)는 `preferred_parent_links`로 본주 힌트·기존 링크(`005380`)를 추적 중인 우선주(`005387`)로 전파한다. `RelinkMemory`는 `(InstrumentId, String)` 단위로 기억해 마스터 복원 직후 새로 생긴 본주 별칭도 최근 14일 항목에 즉시 재연결한다.
  - `StoredNews::with_directory`(`apps/desktop/src-tauri/src/mcp_sources.rs`), `StoredRuleSources::with_directory`, `recent_news_with_parent`(`apps/desktop/src-tauri/src/ipc/instrument_news.rs`), `ProductEvidenceSource`(`apps/desktop/src-tauri/src/deep_research_flow.rs`)는 우선주 조회 시 본주에 귀속된 공시·뉴스도 함께 읽고, 본주 조회 시에는 우선주 전용 항목이 섞이지 않게 단방향으로 제한한다.

### 3. 확률 추정·장중 점검·심층 조사 프롬프트의 한국어 작성 규칙 명시

- MCP 도구 골든 스펙(`fixtures/mcp/tools_list.json` 및 `crates/mcp-server/src/catalog/estimates.rs`)은 바꾸지 않고, 애플리케이션 프롬프트(`crates/application/src/single_estimate.rs`, `crates/application/src/intraday_review.rs`, `apps/desktop/src-tauri/src/deep_research_flow.rs`)에 `submit_estimate`의 `rationale`·`counterargument` 및 `update_thesis` 논거 문장을 뉴스·공시가 비어 있더라도 반드시 자연스러운 한국어로 작성한다는 규칙을 명시한다.

## 버린 대안

- **MCP 도구 설명(`crates/mcp-server/src/catalog/estimates.rs`)을 한국어로 수정**: MCP 도구 골든 스펙(`fixtures/mcp/tools_list.json`)을 불필요하게 흔들고 기존 계약을 변경하므로 배제하고 애플리케이션 프롬프트에서 한국어 출력을 고정했다.
- **우선주 `fetch_share_count`에도 본주 `corp_code` 폴백 허용**: OpenDART 주식수 파서가 `"보통주"` 행을 읽으므로 우선주 주가와 보통주 주식수가 곱해져 퀀트 시가총액·밸류에이션이 왜곡된다. 안전을 위해 `direct_corp_code_for_symbol`로 분리했다.
- **단순 문자열 접두사 매칭으로 본주 추정**: `SK`·`대상`·`가` 등 짧은 이름이나 무관한 5자리 코드 종목의 오매칭 위험이 있어 마스터 내 `CommonShare::Common` 단일 확정과 5자리 코드 접두 규칙으로 제한했다.
