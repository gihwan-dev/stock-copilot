# 종목별 추정 진행 표시와 화면별 "지금 업데이트" 결정 기록 (ADR 0173 경량 절차)

PR 8(AI 작업 진행 표시와 "지금 업데이트")의 후속이다. 주인 결정 두 가지(종목 행마다 "업데이트 중" 표시, 브리핑 카드와 종목 화면에 "지금 업데이트" 버튼)를 구현하며 정한 것을 적는다.

| 범위 | 정한 것 | 다른 선택지 |
|---|---|---|
| 진행 내보내기 | `application::RunEstimateCycle`에 관찰자 포트 `EstimateProgress`(`Queued`·`Running`·`Finished(결과)`·`Released`)를 두고 `observed(...)`로 붙인다. 붙이지 않으면 `NoEstimateProgress`라 기존 호출과 결과가 그대로다. 시작 때 대상 전부를 `Queued`로 알리고, 종목마다 `Running` → `Finished`를 알리며, 멈춤·오류로 손대지 못한 종목은 `Released`로 푼다 | 추정 결과 저장소를 화면이 주기적으로 읽어 진행을 추측, 종목별 `DomainEvent` 추가(이벤트 계약·저장 경로까지 넓어짐) |
| 종목별 상태 보관 | `scheduler::EstimateBoard`가 종목별 단계(`Queued`·`Running`·`Updated`·`Skipped`·`Failed`)를 메모리에만 둔다. 끝난 단계는 그 종목이 다음에 다시 대기·실행될 때까지 남아 종목별 실패가 화면에 보인다. 앱을 다시 켜면 비어 있다 | SQLite에 종목별 실행 기록 저장(스키마·마이그레이션 추가), 끝나면 즉시 지움(실패가 안 보임) |
| 단건 실행 | 종목 화면의 "지금 업데이트"는 그 종목만 다시 추정한다. 예약 작업 `ScheduledJobId::InstrumentEstimate`(`instrument_estimate`, 이벤트 기동, `AiBackground`)를 따로 두고 `RunEstimateCycle::execute_selected`로 요청된 종목만 돈다. 대기·취소·중복 방지·AI 한도는 PR 8의 `JobTriggers`·`JobActivityBoard`·`AiJobQueue` 경로를 그대로 탄다 | 종목 화면에서도 전 종목 추정(`estimates`)을 실행(한 종목 때문에 전 종목 한도를 씀) |
| 단건 요청 묶기 | 단건 작업이 대기·실행 중일 때 다른 종목을 요청하면 같은 실행에 합류한다. 같은 종목을 다시 요청하면 `AlreadyActive`. 취소는 PR 8과 같이 대기 중일 때만 되고, 마지막 요청 종목이 취소되면 작업 요청 자체를 거둔다. 실행이 중간에 끊겨 시도하지 못한 종목은 `Failed`로 정리한다 | 종목마다 작업 인스턴스를 따로 둠(작업 ID가 닫힌 열거형이라 맞지 않음) |
| 화면에 감춤 | `instrument_estimate`는 상태 화면의 작업 목록과 일정 화면에 내지 않는다(P-9: 내부 장치 이름을 드러내지 않음). 종목 화면의 상태와 버튼으로만 보인다 | 상태 화면에 "종목 추정" 행 추가 |
| 화면 갱신 | 종목별 진행이 바뀌면 PR 8의 `UiEvent::JobActivityChanged`를 다시 쓴다. 프런트는 `["status", "estimate-activity"]` 질의 키라 기존 `jobs` 무효화로 함께 새로 읽는다. 추정 작업이 하나도 실행 중이 아닌데 남은 `Queued`·`Running` 단계는 응답에서 뺀다 | 종목별 진행 전용 이벤트 추가 |
| IPC | `get_estimate_activity`·`run_instrument_estimate`·`cancel_instrument_estimate` 세 명령을 추가하고 AI 명령 정책은 모두 `never`다. 브리핑 카드의 버튼은 새 명령 없이 PR 8의 `run_data_job`·`cancel_data_job`을 그 브리핑 종류의 작업으로 부른다 | 브리핑 전용 실행 명령 추가 |
| 프런트 공용 규칙 | 실행·취소·잠금 판단(`manualRunAction`)과 요청 상태(`runRequestState`)는 `shared/ipc/manual-run.ts` 한 곳에 두고 브리핑 카드와 종목 화면이 같이 쓴다. 수동 실행을 받을 수 없으면(`manual_run: unavailable`) 버튼을 내지 않는다 | 화면마다 같은 판단을 따로 구현 |
