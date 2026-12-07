# ADR 0239: 야간 심층 조사·후보 발굴·주간 점검 예약 작업 실연결 및 주간 점검 카드 UI

- 상태: 제안
- 날짜: 2026-12-08
- 결정한 사람: 항목 84 PR-4b 구현 과제 지시
- 관련 작업: `gihwan-dev/gap-pr4b`, `G-06`, `G-07`, `G-08`, `G-12`, ADR 0203, ADR 0238
- 반영한 코드: `crates/application/src/weekly_review.rs`(`execute_scheduled`, `StoredWeeklyReview`, `StoredWeeklyFindings`, `StoredWeeklyFinding`, `StoredScorecardUpdate`, `StoredWeeklyNarrative`, `WeeklyReviewReader`), `crates/adapters/store-sqlite/src/weekly_review.rs`(`WeeklyReviewCards`·`WeeklyReviewReader` 구현), `crates/adapters/store-sqlite/src/shared.rs`(`ResearchWebStore`·`EstimateTaskRepository` 위임), `crates/scheduler/src/research_jobs.rs`(`CandidateDiscoveryJob`, `WeeklyReviewJob`), `apps/desktop/src-tauri/src/ai_runtime.rs`(`AttachedStream`·`RoutedStream` `search_observations` 위임), `apps/desktop/src-tauri/src/deep_research_flow.rs`(`ProductDeepResearchCycle`, `DeepResearchFlowSlot`, `ResearchCheckpointBook`), `apps/desktop/src-tauri/src/weekly_review_flow.rs`(`run_weekly_review`, `AiWeeklyReviewNarrator`, `build_policy_inputs`), `apps/desktop/src-tauri/src/ipc/dashboard_research.rs`(`DashboardReader::discover_candidates`), `apps/desktop/src-tauri/src/ipc/briefing.rs`(`BriefingsScope::WeeklyReview`), `apps/desktop/src-tauri/src/ipc/weekly_review.rs`(`load_weekly_review`), `apps/desktop/src-tauri/src/sector_classes.rs`(`sector_names`), `apps/desktop/src-tauri/src/platform/scheduling.rs`, `apps/desktop/src-tauri/src/platform/scheduled_ports.rs`, `apps/desktop/src-tauri/src/performance_book.rs`(`FeedHistory::candles_of` 상한 날짜 검증), `apps/desktop/src/shared/ipc/weekly-review-*.ts`, `apps/desktop/src/features/weekly-review/`

## 맥락

1. `crates/scheduler/src/types.rs`에 `ScheduledJobId::CandidateDiscovery`와 `ScheduledJobId::WeeklyReview`가 선언돼 있었고 설정 UI(`ipc/schedule.rs`, `settings-ai`)도 두 작업을 받아들일 준비가 돼 있었으나, 실제 `ScheduledJob` 구현과 `platform/scheduling.rs` 등록이 빠져 있었다.
2. `application::RunDeepResearchCycle`과 `application::RunWeeklyReview`는 유스케이스와 포트 계약이 완성돼 있었지만 제품 호출이 0건이었고, `WeeklyReviewCards` 저장 어댑터와 주간 점검 결과를 읽는 IPC·주 화면 카드 UI도 연결되지 않았다.
3. `performance_book.rs`의 `FeedHistory::candles_of`는 캐시 적중 조건으로 시작일(`cached_from <= window.from()`)만 확인해, 오전 조회로 채운 과거 기준 캐시가 같은 날 오후 장 마감 평가(`record_day_from_closes(today)`)에 잘못 적중할 여지가 있었다.

## 결정

| 결정 | 근거 | 버린 대안 |
|---|---|---|
| `crates/scheduler/src/research_jobs.rs`에 `CandidateDiscoveryJob`(매일 KST 16:15, `JobKind::AiBackground`, `MissedPolicy::CatchUpOnce`)과 `WeeklyReviewJob`(매주 토요일 KST 09:00, `JobKind::AiBackground`, `MissedPolicy::CatchUpOnce`)을 구현하고 `register_stored_jobs`에 등록한다 | 두 작업 모두 `StartupPolicy::WaitForSchedule` 기본값을 따라 앱 기동 직후 로그인 CLI를 띄우지 않으며(fin-gaps-decisions G-03), `AiBackground`로 분류되어 채팅 우선·예약 한도(`AiJobQueue`)와 설정 > AI > 예약 작업 화면의 켜기/끄기·시각 조정이 자동으로 연결된다 | 별도 백그라운드 스레드로 실행(스케줄러·한도·설정 제어와 분리), 기동 즉시 실행 |
| `CandidateDiscoveryPort`는 `DashboardReader::discover_candidates`를 통해 기존 ADR 0203 후보 발굴 흐름(`DiscoverCandidates`·근거 종류·종목 경고·7일 노출 이력·`RunPurpose::CandidateDiscovery`)과 동일한 `candidate_lock` 뮤텍스를 공유한다. 같은 KST 날짜·같은 범위의 `Ready` 또는 휴식 중 `Empty` 캐시가 있으면 `AlreadyFresh`로 중복 실행을 막고, 보유 조회·이력 읽기·생성·저장 실패는 `JobError`로 그대로 전파한다 | 화면 on-demand 갱신과 예약 실행이 경합하거나 중복 실행되는 것을 막고, 실패를 빈 카드나 성공으로 삼키지 않는다(`RV-15`) | 후보 발굴 파이프라인을 예약 전용으로 중복 구현 |
| `RunDeepResearchCycle`(`G-06`)은 `deep_research_flow.rs`의 `ProductDeepResearchCycle`(`DeepResearchFlowSlot`)로 구현해 기존 `EstimateCyclePort`(`ScheduledJobId::EstimateCycle`, 기본 01:00 KST)에 연결한다. KST 22:00~06:00 야간 창에서는 6단계 `RunDeepResearch` 파이프라인(승인 웹 검색 쿼리 `MarketOutlook` 실행 및 `AttachedStream`·`RoutedStream`의 `search_observations` 위임 포함)과 자정 경계를 유지하는 야간 세션 키(`now - 6h` KST 날짜), 기존 발행 과제 재사용, `ResearchCheckpointBook`·`QueueBudget`·당야 재시도 트리거로 체크포인트 재개까지 실행한다. 실제 제출 건수만 `submitted`에 집계하고 주간 수동 실행(`OutsideNight`)에서는 기존 단일 추정 순환(`EstimateFlow::cycle`)으로 넘긴다. 시도한 종목이 모두 실패하면 `JobError::ExecutionFailed`를 반환한다 | `docs/design.md` 4.3의 "종목 추정 순환(주로 야간, 심층 연구)" 정의와 일치하며 새 `ScheduledJobId` 없이 기존 예약 설정·활동 표시를 재사용한다. 채팅 끼어듦(`RateLimited`·`Waiting`) 시 단계 체크포인트·발행 과제·다음 종목 커서를 자정 이후까지 보존해 당야 재개를 보장하고, 선택 모델·관측 모델(`ActualModel`)과 심층 조사 프롬프트 해시를 `EstimateRunIdentity`에 기록한다 | 주간 수동 실행까지 무조건 중단, 실패 종목 전체를 성공 0건으로 삼킴, 자정 경계 키 불일치 |
| `WeeklyReviewCards`와 `WeeklyReviewReader`는 `crates/adapters/store-sqlite/src/weekly_review.rs`에서 기존 `dashboard_research` 표(`section = "weekly_review"`)와 결정적 `Encoder`/`Decoder` 코덱으로 구현한다. 예약 실행은 `RunWeeklyReview::execute_scheduled`로 해당 주 토요일 기준일을 계산해 토요일 오후·일요일 만회(`CatchUpOnce`)와 사용자 지정 시각에서도 주 1회 정상 실행되며 이미 완료된 주는 `AlreadyDone`으로 중복 차단한다. 최신 카드는 기존 `get_briefings` 명령의 `BriefingsScope::WeeklyReview` 범위로 조회하고 업종 위반은 `SectorClasses::sector_names`로 한글 업종명을 표시한다 | 새 SQLite 마이그레이션과 71번째 Tauri IPC 명령(`generate_context!` 스택 프레임 확장) 없이 기존 암호화 DB 표와 `BriefingsScope` 확장을 재사용하며, 기존 `RunWeeklyReview::execute`·`weekly_review_slot` 계약과 `disable_control` 고정 `#[expect]` 수(3건)를 유지한다 | 메모리 전용 보관, 별도 71번째 IPC 명령 추가, `domain` 기존 테스트 변경 |
| 주 화면의 `HomeBriefing` 영역(`BriefingCard`·`ImportantDisclosureCards` 아래)에 `WeeklyReviewCard`를 배치한다. 모든 문구는 `features/weekly-review/messages.ts`의 쉬운 일상 한국어로 작성하고, 디자인 시스템 컴포넌트(`Card`·`Badge`·`DataText`·`EmptyState`·`Inline`·`Skeleton`·`Stack`·`Text`)만 쓰며 `Card`(`<h3>`) 안에 `Section`(`<h2>`)을 중첩하지 않는다 | `docs/tasks.md` `G-08`("결과는 주 화면 카드")에 부합하며 기존 독 패널 레이아웃(`dockPanels`)과 키보드 이동·최소 창(`960x640`) 채움 규칙을 깨지 않는다 | 새 독 탭 추가(기존 저장 레이아웃과 충돌), 금지 전문용어 노출 |
| `FeedHistory::candles_of` 캐시에 `fetched_through = domain::last_valuation_date(now)`를 함께 저장하고 조회 시 `entry.fetched_through >= window.to()`를 확인한다 | 과거 다일 백필 중 선행 일봉 캐시 재사용은 유지하면서, 오전 조회(`last_valuation_date == 전일`) 캐시가 당일 장 마감(`window.to() == 당일`) 조회에 잘못 적중하는 문제를 차단한다 | 일봉 캐시 전체 제거(다일 백필 시 불필요한 반복 API 호출 증가) |

## 검증

- `crates/scheduler/src/research_jobs_tests.rs`: `CandidateDiscoveryJob`·`WeeklyReviewJob` 기본 시각·`AiBackground` 속성·결과 코드·토요일 스케줄 실행을 검증한다.
- `crates/adapters/store-sqlite/src/weekly_review.rs`: `WeeklyReviewCards`·`WeeklyReviewReader`의 DB 재오픈 영속성·`last_week` 조회·위반/불가/실패 상태 왕복 직렬화를 검증한다.
- `apps/desktop/src-tauri/src/main.rs`(`scheduled_research_wiring_tests`), `apps/desktop/src-tauri/src/ai_runtime/tests.rs`, `apps/desktop/src-tauri/src/tests/scheduled_research_wiring.rs`: `register_stored_jobs` 등록 및 기동 시 미실행, 주간 점검의 토요일 오후·일요일 만회 실행·같은 주 중복 차단·포트폴리오 누락 실패 전파·`BriefingsScope::WeeklyReview` IPC 조회·한글 업종명 변환, 후보 발굴의 실패 전파 및 당일 중복 차단, 야간 심층 조사의 주간 `OutsideNight`·첫 이벤트 `RateLimited` 일시정지·자정 경계(`23:55` -> `00:05`) 체크포인트 및 발행 과제 재사용 후 실제 추정 제출·`AiAvailability<McpAttachedAi<RoutedAi>>` `search_observations` 위임·전체 실패 전파, `FeedHistory::candles_of` 오전 캐시 미적중 및 백필 재사용을 검증한다.
- `apps/desktop/src/shared/ipc/weekly-review-schema.test.ts` 및 `apps/desktop/src/features/weekly-review/ui/WeeklyReviewCard.test.tsx`: IPC 스키마 검증과 `@testing-library/react` DOM 렌더링(로딩·빈 상태·오류 재시도·종목 클릭·이상 없음·성적표 실패·요약 중단)을 검증한다.
- `u09-portfolio`, `u25-ux6-terms`, `screen-dashboard-fill`, `screen-window-fill`, `ds-style`, `ds-overflow`, `knip-check`, `vitest-check`, `generated-files`, `prettier --check`: 홈 개요 계약, 금지어 0건, 최소 창·라이트/다크 테마 채움 통과, 생성 바인딩 및 포맷 동기화를 검증한다.

## 남은 한계

- `ResearchCheckpointBook`은 프로세스 메모리 안에 유지되므로, 야간 심층 조사가 채팅 끼어듦으로 중단된 뒤 앱이 완전히 종료·재시작되면 해당 종목은 단계 0부터 다시 시작한다(같은 실행 중 재개는 체크포인트에서 바로 이어 간다).
- `AiResearchConcluder`는 현재 확률 추정 제출 경로를 우선 연결하며, 자동 논거 노트 패치(`ThesisPatch`) 구조화 편집은 후속 프롬프트·스키마 정교화 대상이다.
