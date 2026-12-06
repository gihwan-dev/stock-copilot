# ADR 0218: 규칙 신호 스냅숏과 5·20·60거래일 사후 성과 판정을 비율만으로 기록하고 자동 실행한다

- 상태: 제안
- 날짜: 2026-12-06
- 결정한 사람: 사용자(항목 81 확정 조건: 판정 기간 5·20·60거래일, 건너뛴 신호 연결은 새 명령 `skip_signal_occurrence`, 내보내기 종목 코드 포함, 2단계 화면·채팅 이벤트 보류, 주 1회 내보내기·봇 평가)
- 관련 작업: 항목 81 1단계 PR A(`gihwan-dev/rule-signal-outcome`), ADR 0204(B1/S2 규칙 신호), ADR 0212(손절선 미리보기·평가 정의 일치)

## 배경

ADR 0204로 매수(B1)·매도(S2) 규칙 신호를 도입하고 ADR 0212로 합성 일봉 기준 정의 일치를 확인했지만, 앱이 실제로 띄운 규칙 신호가 사후에 어떤 성과를 냈는지 기록하는 경로가 없었다. 규칙 상수를 바꾸거나 조건 경계를 개선하려면 각 신호가 어느 규칙 버전과 측정값에서 나왔는지, 그리고 신호 이후 5·20·60거래일 동안 지수 대비 얼마나 오르내렸는지를 같은 기준으로 쌓아야 한다.

항목 81은 두 PR로 나눈다. 이번 PR A는 규칙 버전·스냅숏 저장·5·20·60거래일 사후 성과 판정·장 마감 뒤 자동 실행을 맡고, 후속 PR B가 사용자 반응(`signal_responses`)·`skip_signal_occurrence`·성적표 탭을 붙인다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `RuleVersion`은 `domain` 내부 FNV-1a 64비트 해시(소문자 16진 16자)로 규칙 상수 묶음(`RuleParameters`)을 직렬 해시해 계산한다 | 보안·암호화 용도가 아니라 규칙 상수 변경 감지용 식별자다. `domain`은 `arch-check`상 `time`·`rust_decimal`만 허용하므로 외부 크레이트(`sha2`)를 늘리지 않고 결정적 버전을 얻을 수 있다. 상수 하나를 바꾸면 버전이 달라짐을 단위 테스트로 고정한다 | `domain` 허용 의존성에 `sha2` 추가, 수동 버전 문자열 관리(상수 변경 시 누락 위험) |
| 측정값 보고는 `crates/domain/src/rule_signal/measure.rs` 자식 모듈에 두고 `measure_rule_signal`이 기존 `assess_buy_rule`과 같은 내부 함수를 호출해 비율 7종(종가/MA60, MA20/MA60, 종가/252일 고가, 20일 상대강도, 종가/직전 20일 고가, 5일/60일 거래량 비, 손절선/종가)과 조건별 판정, 손절 상태(`Breached`·`Holding`·`Unavailable`)를 낸다 | `rule_signal.rs` 내부 상수·계산 함수를 공개하지 않고 기존 `assess_buy_rule` 동작을 건드리지 않는다. 금액·수량·평균단가·손절 가격 절대값은 저장하지 않고 비율만 남겨 계좌 규모 노출을 피한다. 주인 결정에 따라 개선용 내보내기·분석을 위해 종목 코드(`Symbol`)는 포함한다 | `assess_buy_rule` 반환 타입 변경(기존 호출부와 테스트 광범위 수정), 손절선 가격·보유 금액 함께 저장 |
| `domain::rule_signal_outcome`이 5·20·60거래일 성과를 `Pending`·`Resolved`·`Unavailable`(봉 없음·거래정지·지수 없음·가격 단절)로 판정한다. 진입은 신호가 뜬 뒤 실제로 살 수 있었던 첫 가격이다: 진입 하한일은 신호 기준일(마지막 확정 일봉 날짜)과 `raised_at`의 거래소 현지 날짜 중 늦은 날이고, 그다음 지수 거래일의 종목 시가로 진입한다. 장 마감 뒤 신호는 다음 거래일 시가(`NextTradingDayOpen`), 장중·장 시작 전·당일 봉 확정 전 신호는 그다음 거래일 시가(`OpenAfterRaisedDay`)다. 진입일 종목 봉이 거래량 0이거나 빠졌는데 뒤 봉이 있으면 거래정지(`TradingHalt`)다. 신호일 종가 대체 진입은 쓰지 않는다. 거래 비용은 `fixtures/signal-eval/README.md`와 같은 KR 수수료 0.015%+매도세 0.20%, US 수수료 0.10%+규제비 0.02%를 적용하고 매도 신호는 `signal_return` 관례대로 수익률과 초과수익 부호를 뒤집는다. 지수 ETF(`069500`·`SPY`) 일봉을 거래일 달력으로 쓴다. 목표 거래일에 종목 봉이 없고 뒤 봉도 없으면, 지수가 종목의 마지막 봉 뒤로 20거래일 이상 나아간 뒤에만 마지막 종가로 판정하고 상장폐지 표지(`Delisted`)를 붙인다(정리매매 구간 마지막 10봉은 가격 단절 제외). 그 전에는 거래정지·자료 지연과 구별할 수 없으므로 `Pending`이다. 같은 원칙으로 지수 봉이 모자라면 종목 봉이 기간+20거래일에 닿기 전까지, 종목 봉이 비면 지수 봉이 기간+20거래일에 닿기 전까지 `Pending`이다. 통화 불일치·날짜 역순 같은 잘못된 봉만 즉시 `Unavailable`이다 | 평가 도구(`fixtures/signal-eval`)와 같은 수익·비용 정의로 실전 신호를 채점해야 백테스트와 실전 비교가 어긋나지 않는다. 판정 기록은 추가 전용이라 잘못 굳은 결과를 고칠 수 없으므로, 신호보다 먼저 나온 가격을 쓰지 않고 확정할 수 없는 동안은 기다린다. 상장폐지 종목을 `Unavailable`로만 버리면 생존 편향이 생긴다 | 신호일 종가 대체 진입(신호보다 앞선 가격), 장중 신호도 신호 기준일 다음 날 시가로 진입(같은 날 시가는 신호보다 앞섬), 목표일 종목 봉이 비면 즉시 상장폐지 판정(하루 거래정지·자료 지연이 영구 기록됨), 종목 마스터 상장 상태로만 상장폐지 판정(판정 시점의 마스터에 폐지 종목이 남지 않을 수 있음) |
| `application::SignalEvaluationData`에 기본 구현이 있는 `raised(...)` 훅을 추가하고 `evaluate_prepared`에서 커밋 결과가 `Applied`이며 상태 전이가 `Raised`·`Reversed`일 때만 호출한다. `EvaluateSignalOutcome`에는 필드를 추가하지 않는다 | 기본 구현 덕분에 기존 테스트 대역과 호출부가 깨지지 않는다. 스냅숏 저장은 실제 신호가 기록된 뒤에만 일어난다 | `EvaluateSignalOutcome` 확장(기존 구조 분해·테스트 수정 유발), `evaluate_prepared` 바깥에서 규칙 재계산 |
| SQLite 마이그레이션 `0028_rule_signal_outcomes.sql`로 추가 전용 `rule_signal_snapshots`·`rule_signal_outcomes` 표를 둔다. `rule_signal_snapshots`는 PR B 연계를 위해 nullable `occurrence_id`를 두고, `rule_signal_outcomes`는 `UNIQUE(snapshot_id, horizon)`과 `horizon IN (5, 20, 60)` 제약 및 `no_update`·`no_delete`·`no_replace` 트리거를 둔다. 수치 비율은 `snapshot_payload`·`outcome_payload`에 저장소 공용 길이 접두 부호화(`estimates::codec`)로 담아 금액 열 규칙(`schema.rs`)과 분리한다. 내보내기 형식(주 1회 내보내기·분석)은 PR B에서 정한다 | 사후 판정 기록은 감사·분석 이력이므로 추가 전용 불변 표가 맞다. 스냅숏·기간 쌍당 중복 기록을 데이터베이스 제약으로 막는다 | 기존 `signals` 표에 열 추가(금액·수량 정책과 스키마 결합 증가), 갱신 가능한 표 |
| 판정 작업의 집계는 `scheduler::resolve_rule_signals` 한 곳에서 하고 데스크톱 포트도 이 함수를 부른다. 읽기·저장 실패가 하나라도 있으면 작업은 실패로 기록하고(이미 기록한 판정은 남고 남은 기간은 다음 회차에 다시 시도), 지수 종목을 해석하지 못하거나 조회 창을 만들지 못하면 빈 일봉이 아니라 읽기 실패로 올린다 | 실패를 판정 불가 개수에 섞으면 전부 실패해도 작업 기록에 성공으로 남고, 빈 일봉으로 돌려주면 판정 불가가 영구 기록된다 | 데스크톱 포트에 같은 집계 코드를 복제, 실패를 `unavailable`로 집계 |
| `scheduler::ScheduledJobId`에 `RuleSignalResolution`(국내 장 마감 40분 뒤, 기본 16:10, 시작 시 실행)과 `UsRuleSignalResolution`(미국 장 마감 30분 뒤, 기본 06:30, 예약 대기)을 추가하고, 데스크톱 `platform/scheduling.rs`의 `register_stored_jobs`(`ResolutionDataSlot` 분기)에 등록한다. 두 작업은 화면 데이터 상태(`data_job`)와 일정 표시(`ui_job`)에서 `None`으로 숨긴다 | 내부 백그라운드 판정 작업을 사용자 화면과 설정에 드러내지 않는 단순함 원칙(P-8)을 지킨다. `main.rs` 변경 없이 기존 `EstimateResolutionJob` 옆에 대칭으로 연결한다 | `EstimateResolutionJob` 안에 규칙 성과 판정을 섞기(실패·재시도 단위 혼재), 화면 일정 목록에 노출 |

## 결과

- 규칙 매수·매도 신호가 새로 뜨거나 방향이 뒤집힐 때마다 `rule_signal_snapshots`에 규칙 버전·종목 코드·조건 판정·비율 측정값 7종이 추가 전용으로 쌓인다.
- 장 마감 뒤 자동 작업이 미판정 스냅숏의 5·20·60거래일 성과를 수정주가 일봉과 기준 지수 ETF 일봉으로 판정해 `rule_signal_outcomes`에 기록한다.
- `RuleVersion`은 규칙 상수만 감지한다. 조건 판정 로직을 바꾸는 변경은 `RuleParameters`에 판별 상수를 더하거나 값을 바꿔 버전을 올려야 같은 버전끼리 비교가 유효하다.
- 판정이 확정되지 않은 스냅숏(5거래일 전, 상장폐지 확인 대기)은 매 회차 종목·지수 일봉을 다시 읽는다.
- 마이그레이션 `0028` 추가로 `store-sqlite`의 스키마 스냅숏(`schema.snapshot.sql`)과 기존 마이그레이션 수·`sqlite_master` 객체 수 검증 테스트 2건(`migration_tests.rs`, `tests.rs`)이 갱신된다.
- PR B는 `rule_signal_snapshots.occurrence_id`와 `rule_signal_outcomes`를 그대로 이어받아 `signal_responses`, `skip_signal_occurrence`, 성적표 탭을 붙일 수 있다.

## 알려진 한계

- 거래정지가 20거래일 넘게 이어질 때 토스가 정지일 봉을 아예 빼고 돌려주면, 확인 기간이 지난 뒤 `Delisted`로 영구 기록될 수 있다. 정지일 봉을 거래량 0으로 준다면 `TradingHalt`로 맞게 판정된다. 토스가 정지일 봉을 어느 쪽으로 주는지는 확인하지 않았고, 이 한계는 추측에 기댄 것이다.
- 미국 종목의 진입 하한일은 토스 미국 일봉의 날짜가 미 동부 세션 날짜라는 가정에 기댄다. 일봉 날짜가 한국 시간 날짜로 붙는다면 진입일·목표일이 하루씩 어긋날 수 있다. ADR 0193은 "응답 오프셋의 자정"이라고만 적었으며, 실제 응답으로 확인하지 않았다.
