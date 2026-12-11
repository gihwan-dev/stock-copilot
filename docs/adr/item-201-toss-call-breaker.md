# ADR 초안: 토스 조회 연결 차단기와 배치 회차 중단

- 상태: 제안
- 날짜: 2026-12-11
- 결정한 사람: 조정자 지시(항목 201: 토스 API 연결 실패·429 때 호출 폭주 막기, Rust 부분)
- 관련: `crates/adapters/broker-toss`(`connection_breaker.rs`, `http.rs`, `diagnostics.rs`), `crates/application`(`batch_flow.rs`, `rule_signal_outcome.rs`, `resolve_estimates.rs`, `diagnostics.rs`), 앱 `sector_classes.rs`, `ipc/dashboard_research/deterministic.rs`, `diagnostics_log.rs`
- 바꾸지 않는 것: ADR 0097의 그룹 속도 제한기와 `X-RateLimit-Limit` 해석

## 맥락

2026-12-10 08:03~08:07과 08:47에 `GET /api/v1/candles`·`prices`가 `transport=connect`로 분당 약 1,000건, 건당 2~10ms에 실패했다. 토스 조회 클라이언트는 전송 오류를 그대로 돌려주고 다음 요청을 막지 않는다. 남은 제동은 그룹 간격 제한기뿐이다. 규칙 신호 결과 판정, 추정 판정, 후보 비교 수집은 한 항목이 연결 실패로 끝나도 남은 항목을 계속 읽었다.

같은 날 19:12~21:42에는 `sectors/{sectorId}/stocks`가 30분마다 약 1,170건 나갔다. `SectorClasses`의 snapshot 경로(주간 점검의 `sector_names`, 보유 분류의 `assignments`)는 실패 뒤 재시도 간격이 0이라, 섹터 목록 조회가 실패한 동안 매 조회가 새 조회를 띄울 수 있었다.

429 판단에 쓸 `X-RateLimit-*` 값은 기록에 남지 않았다.

## 결정

1. **연결 차단기(조회 클라이언트만)**: `TossHttpClient::get`(읽기 GET)에만 둔다. 주문 경로(`broker-toss-trade`)는 자체 클라이언트라 공유하지 않는다. 토큰 발급(`send_token`)과 공개 문서 조회(`get_public_doc`)에도 걸지 않는다. 토큰 발급은 주문 경로도 쓰기 때문이다. 클라이언트 객체마다 차단기가 하나다.
   - 전송 단계 실패 중 `connect`와 `timeout`만 센다. 본문 수신 실패(`body`), 크기 초과, 그 밖의 실패와 HTTP 상태 응답(429·5xx 포함)은 세지 않는다.
   - 첫 연결 실패에서 1초 동안 막는다. 막는 동안의 `get`은 그룹 차례를 얻은 뒤 간격 대기와 전송 없이 바로 `TossHttpError::Transport`(포트에서는 `Unavailable { Network }`)를 돌려준다.
   - 막는 시간이 지나면 다음 요청 하나가 시험 삼아 나간다. 그 요청이 다시 연결에 실패하면 막는 시간을 두 배로 늘린다(1→2→4→…→60초, 상한 60초). 막기 전에 이미 보낸 요청이 늦게 실패한 것(보낸 시각이 막는 기한보다 앞선 것)은 늘리지 않는다. 동시에 나간 요청들의 실패가 한꺼번에 막는 시간을 부풀리지 않게 하려는 것이다.
   - 어떤 요청이든 HTTP 응답을 받으면 차단을 풀고 처음 상태로 돌아간다.
   - 시각은 주입한 `Clock`만 읽는다. 대기하지 않으므로 `RequestWait`를 쓰지 않는다.
2. **진단 기록**: 막는 동안 거절한 요청은 한 건씩 기록하지 않는다. 차단을 시작할 때 `toss-call GET <경로> circuit=open hold_s=1` 한 줄, 응답을 받아 풀 때 `toss-call GET <경로> circuit=closed skipped=<거절 건수>` 한 줄만 남긴다. 시험 삼아 나간 요청의 실패는 기존 `transport=connect` 줄로 남는다(막는 시간이 늘수록 줄어 최대 분당 1줄). 두 줄은 30분 성공 합계에 넣지 않고 바로 쓴다.
3. **429 근거 기록**: 2xx가 아닌 응답에 `X-RateLimit-Limit`, `X-RateLimit-Remaining`, `X-RateLimit-Reset`, `Retry-After` 중 ASCII 숫자로만 된 값이 하나라도 있으면 `toss-call` 줄에 `limit=`·`remaining=`·`reset=`·`retry_after=`로 숫자만 덧붙인다. 숫자가 아닌 값(날짜 형식 등)은 버린다. 2xx 응답은 기존처럼 30분 합계로만 센다. 리미터의 `X-RateLimit-Limit` 해석은 바꾸지 않는다. 실제 값을 확인한 뒤 ADR 0097을 고칠지 정한다.
4. **배치 회차 중단**: `application::BatchFlow::after_read(&PortError)`가 `Unavailable { Network | RateLimited }`이면 `Halt`, 나머지는 `Continue`다. 아래 루프는 `Halt`를 처음 만나면 이번 회차의 남은 항목을 읽지 않는다. 남은 항목은 저장하지 않으므로 다음 회차에 다시 읽는다.
   - 규칙 신호 결과 판정(`ResolveRuleSignalOutcomes`): 실패한 항목의 보고(`ReadFailed`)까지만 내고 멈춘다. 작업은 기존처럼 실패로 끝난다.
   - 추정 판정(`ResolveEstimates`): 실패한 항목은 기존처럼 `record_unavailable`로 사유를 남기고 멈춘다.
   - 후보 비교 수집(`gather_comparison`): 수집 회차가 공유하는 중단 표시를 두고, 표시가 선 뒤 시작하거나 일봉을 읽으려는 항목은 일봉을 읽지 않고 `Deferred`(다음 새로 고침 때 다시 읽음)로 둔다. 동시 수집 중 이미 일봉을 요청한 항목은 그대로 끝난다.
   - 섹터 구성 조회(`SectorClasses`의 `fetch`): 섹터별 구성 조회 중 `Halt`를 만나면 남은 섹터를 읽지 않고 부분 결과(900초 재사용)로 둔다.
   - 서버 오류·점검·토큰 만료·접근 거부·응답 불일치는 회차를 멈추지 않는다. 연결 차단기와 그룹 제한기가 각각 다른 제동을 맡는다.
5. **섹터 목록 실패의 재시도 간격**: snapshot 경로도 섹터 목록 조회가 `Unavailable`(네트워크·한도·서버 오류·점검·토큰 만료)로 실패했으면 기존 `RETRY_DELAY`(60초)가 지나기 전에는 다시 조회하지 않는다. 접근 거부·응답 불일치 같은 다른 실패는 기존처럼 다음 조회에서 다시 시도한다. 기존 시험 `a_failed_sector_list_still_marks_etfs_and_retries_later`가 접근 거부 실패의 즉시 재시도를 고정하고 있고, 그 시험의 기대값은 바꾸지 않는다.

## 버린 대안

- **차단기를 그룹 제한기(`RateLimiter`) 안에 둔다**: 그룹마다 막게 되어 연결이 끊긴 동안 그룹 수만큼 시험 요청이 나간다. 연결 상태는 그룹과 무관하므로 클라이언트에 하나만 둔다.
- **거절한 요청을 한 건씩 `transport=blocked-locally`로 기록**: 장애 동안 기록이 다시 폭주한다.
- **기록 구조체 `BrokerCall`에 필드를 더한다**: 기존 시험이 구조체 리터럴로 만든다. 필드를 더하면 기존 시험을 고쳐야 한다. 대신 `CallResult`에 `StatusWithQuota`, `Paused`, `Resumed` 변형을 더했다.
- **snapshot 경로의 모든 실패에 60초를 적용**: 기존 시험의 기대값(접근 거부는 바로 다시 시도)을 바꿔야 한다.
- **호출원(어느 작업이 불렀는지)을 기록에 남긴다**: 조회 포트(`BrokerRead` 등)와 앱 조립부 전체에 호출원 값을 흘려야 한다. 이번 범위를 넘어서 하지 않았다.

## 미해결

- 호출원 코드 기록(위 대안). 필요하면 별도 항목으로 포트 계약을 넓힌다.
- `X-RateLimit-Limit`을 초당 속도로 해석하는 ADR 0097의 가정은 실측 값(`limit=`·`reset=`) 확인 뒤 판단한다.
- 연결 차단기는 같은 클라이언트를 공유하는 호출에만 걸린다. 앱은 조회용·스트림용 클라이언트를 따로 만든다(ADR 0097 인계와 같다).
