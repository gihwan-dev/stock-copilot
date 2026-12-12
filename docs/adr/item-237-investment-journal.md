# ADR: 투자 일지를 앱에 두고, 어떤 에이전트든 읽게 하며, 에이전트가 리뷰를 단다 (항목 237)

- 상태: 확정 (2026-12-11 주인이 결정 1~5를 모두 추천안 (가)로 골랐다. 단계 1 구현됨)
- 날짜: 2026-12-11
- 결정한 사람: 주인(결정 1~5), 구현 담당(조사·단계 1 구현)
- 관련: architecture 2.1(프로세스)·의존 규칙, design SEC-3·AI·UX, ADR 0181(진단 기록), ADR 0264(도킹 위젯 필수 로딩 상태), M-01(MCP 서버 뼈대), 항목 228 데몬 분리 초안(`origin/gihwan-dev/daemon-split-adr-228`의 `docs/adr/item-228-app-daemon-split.md`, PR #104)
- 바꾸지 않는 것: AI는 확률과 근거만 낸다, 사람 승인 없는 주문 경로 금지, AI·MCP 쪽 코드는 주문 전송 포트에 닿지 않는다, 단순함 원칙 P-1~P-10

## 배경

주인 요청: "투자 일지를 작성할 수 있는 기능을 추가하고 싶다. 이 일지는 어떤 에이전트든 읽을 수 있어야 한다. 그날그날 생각나는 것을 적을 것이다. 에이전트가 일지에 리뷰도 달아 주면 좋겠다."

요구를 셋으로 나눈다.

1. 쓰기: 날짜별 자유 글을 빠르게 적는다. 절차·설정을 늘리지 않는다(P-1~P-10).
2. 읽기: 앱 안 AI(채팅·브리핑·리뷰)와 앱 밖 에이전트(Claude Code, Codex 등)가 모두 읽는다.
3. 리뷰: 에이전트가 일지 항목에 리뷰를 단다. 리뷰는 일지 본문과 따로 저장하고, 사용자 글을 고치지 않는다.

## 조사 결과

### 1. 지금의 결합 지점

| 지점 | 위치 | 일지와의 관계 |
|---|---|---|
| AI 실행 종류 | `application::RunPurpose`(`crates/application/src/ai_request.rs:146-162`) 15가지. `RunKind`는 `Analysis`(MCP 도구 사용)와 `Collection`(웹 검색만) | 리뷰 실행에 `RunPurpose::JournalReview`를 하나 더한다. `Analysis` 종류다 |
| 프롬프트 한도 | `AnalysisPrompt::try_new` 64KiB(`ai_request.rs:66-74`). 넘으면 `PromptError::TooLong` | 일지를 프롬프트에 직접 붙이면 이 한도에 걸린다. 채팅처럼 도구로 읽게 하면 한도 밖이다 |
| 채팅 맥락 조립 | `build_chat_prompt`(`send_chat_message.rs:284-323`)는 화면 맥락(종목·시장·기간) 꼬리표와 사용자 글만 넣는다. 나머지 맥락은 AI가 MCP 도구로 읽는다 | 일지는 "읽기 도구"로 넣는 것이 기존 방식과 맞다 |
| 브리핑 맥락 조립 | `structured_briefing::build_prompt`(`structured_briefing.rs:209-248`)가 보유·시장 수치·외부 자료를 `<holdings>`·`<code_facts>`·`<untrusted_text>` 구역으로 코드가 붙인다 | 브리핑에 일지를 넣는다면 `<untrusted_text>` 구역에 최근 며칠치를 잘라 붙인다(단계 4 이후 선택) |
| 앱 명령 → AI 도구 | Tauri 명령마다 `ai_commands/policy.rs`의 `AiPolicy`(`Read`·`WriteDirect`·`Confirm`·`Never`)를 매기면 채팅 AI에 `app_<명령>` 도구로 노출된다(`app_get_briefings` 등, `send_chat_message.rs:47-70`) | `get_journal`(Read), `add_journal_review`(WriteDirect)를 이 표에 올리면 채팅 AI가 일지를 읽고 리뷰를 단다. 사용자 글 쓰기 명령은 `Never`로 둬 AI가 일지 본문을 못 바꾸게 한다 |
| 분석 도구 카탈로그 | `mcp-server/src/catalog/*`(포트폴리오·시장·뉴스·조사·논지 등). `thesis.rs`는 종목별 논지 읽기·쓰기 도구 | 신호 판정·조사 실행이 일지를 읽게 하려면 이 카탈로그에 `get_journal`을 더한다(단계 4 이후 선택) |
| 공급자별 차이 | Claude Code: `--tools ""` + `--allowedTools mcp__stock__*`(`ai-claude-code/src/command.rs:702-745`), 채팅은 `--append-system-prompt CHAT_SYSTEM_PROMPT`. Codex: `app_server` 설정의 `mcp_servers`(`ai-codex/src/provider.rs:352-369`). 허용 도구 목록은 등록된 레지스트리에서 만든다(`main.rs:5193`, `5235`) | 도구를 레지스트리에 등록하면 두 공급자 모두 자동으로 허용된다. 공급자별 코드 변경은 없다. 모델 선택은 기존 `ai_preferences`를 따른다 |
| MCP 연결 보호 | 실행별 Unix 소켓 0700/0600, 256비트 토큰, 상대 uid·부모 PID·실행 파일 경로 검사(`mcp-server/src/peer.rs`, M-01). `mcp-bridge`가 stdio를 소켓으로 잇는다 | 앱이 띄운 CLI 자식만 붙을 수 있다. 앱 밖 에이전트는 이 서버에 그대로 붙지 못한다(아래 2절) |
| 저장 | `store-sqlite` 단일 쓰기 스레드 `encrypted-store-writer`(`worker.rs:39`), SQLCipher 키로 암호화, 마이그레이션 `migrations/00NN_*.sql`(지금 0029까지)과 `schema.snapshot.sql` | 새 마이그레이션 `0030_journal.sql` 한 개와 스냅숏 갱신 |
| 백업 | `scheduler::DailyBackupJob` → `store-sqlite/src/backup.rs` `create_backup`이 DB 전체를 하루 한 번 복사·검증, 7일 보관 | 같은 DB의 표이므로 자동 포함된다. 추가 작업 없음 |
| 진단 기록 | `application::DiagnosticEvent`(`diagnostics.rs:283-312`) 열거형, ADR 0181 가린 한 줄 기록 | 리뷰 실패는 새 종류를 늘리지 않고 기존 `Job(JobDiagnosis)`(예약 리뷰) 또는 `AiJobFinishRecord`(AI 작업 기록)로 남긴다 |
| 화면 | 도킹 패널 8개 고정 목록(`shared/lib/dock-panels.ts:24-33`), 패널마다 `DockWidgetSlot{content, loading}` 필수(ADR 0264), `WidgetFrame`이 `loading.phase`를 받아 탭바 슬롯에 표시, 400ms 뒤 표시·600ms 유지(`dockLoadingPace`) | 일지 패널을 9번째 패널로 더하거나 보조 화면(`app/aux-views.tsx`)으로 둔다 |

### 2. "어떤 에이전트든": 앱 밖 에이전트의 읽기 경로 후보

| 후보 | 방법 | 비용 | 위험 |
|---|---|---|---|
| A. SQLite 직접 읽기 | 외부 에이전트가 앱 데이터 폴더의 DB를 연다 | 앱 쪽 작업 0 | DB가 SQLCipher로 암호화돼 키(키체인) 없이는 못 읽는다. 키를 외부에 주면 계좌·주문 기록 전체가 열린다. WAL 쓰기 중 읽기 일관성도 외부 도구가 책임져야 한다. **버림** |
| B. 날짜별 Markdown 내보내기 (DB가 원본, 파일은 사본) | 앱이 저장할 때마다 `~/Library/Application Support/<앱>/journal/YYYY-MM-DD.md`(또는 주인이 고른 폴더)에 그날 일지와 리뷰를 다시 쓴다. 파일은 앱만 쓰고, 외부는 읽기만 한다 | 작음. 쓰기 후 원자적 교체(임시 파일 → rename) 한 함수, 폴더 권한 0700 | 동시 쓰기 없음(앱만 씀). 외부 에이전트가 파일을 고쳐도 다음 저장 때 덮인다는 점을 문서화한다. 평문이므로 개인 정보가 암호화 밖에 놓인다. 일지에 계좌 수치를 적으면 그것도 평문이 된다. Spotlight·Time Machine에 잡힌다 |
| C. Markdown 파일이 원본 | 앱과 외부 에이전트가 모두 파일을 읽고 쓴다 | 중간. 파일 감시, 충돌 처리, DB 색인 재생성 | 동시 쓰기 충돌(앱 저장 vs 외부 편집기), 리뷰를 외부가 마음대로 써 넣을 수 있다. 백업이 DB 백업과 따로 놀게 된다. 항목 228 데몬 분리 뒤에는 데몬과 화면·외부 셋이 파일을 다툰다 |
| D. 앱이 띄우는 상시 MCP 서버(읽기 전용) | 지금 실행별 MCP 서버와 별도로 "외부 에이전트용" 소켓을 상시 열고, 일지 읽기·리뷰 쓰기 도구만 준다. 외부 CLI는 `mcp-bridge`를 MCP 서버로 등록해 붙는다 | 큼. 인증 모델이 다르다(부모 PID 검사를 쓸 수 없다. 외부 CLI는 앱의 자식이 아니다). 토큰을 파일로 나눠 주거나 코드 서명 검사를 새로 해야 한다 | 앱이 꺼져 있으면 못 읽는다. 항목 228이 앱을 데몬으로 나누면 이 서버는 데몬에 두는 것이 맞다(데몬이 상주하므로 "앱이 꺼져 있음" 문제가 사라진다). 228 전에 만들면 옮기는 일이 생긴다 |
| E. CLI 명령 (`stock-copilot journal read --date …`) | 앱 번들 안 실행 파일이 DB를 읽기 전용으로 열어 출력한다 | 중간. 키체인 읽기 권한은 같은 서명 식별자면 확인 창 없이 된다(228 단계 0 실측) | CLI가 DB 키를 쥐므로 출력 범위를 일지로 제한하는 코드가 유일한 방어다. 앱이 쓰는 중에 다른 프로세스가 같은 DB를 열게 된다(228 문서: 프로세스 간 잠금 없음) |

정리: 지금 바로 할 수 있고 위험이 작은 것은 B다. 228 데몬이 들어오면 D를 데몬 쪽에 얹어 "리뷰 쓰기"까지 외부에 여는 것이 자연스럽다. A·C는 버리고, E는 D와 겹쳐 따로 만들지 않는다.

### 3. 저장 설계

- 마이그레이션 `0030_journal.sql`:
  - `journal_entries(id TEXT PRIMARY KEY, entry_date TEXT NOT NULL, body TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL)` — 날짜당 여러 항목을 허용한다(생각날 때마다 한 줄씩 적는 사용 방식).
  - `journal_entry_symbols(entry_id, symbol)` — 종목 연결(결정 3에서 고를 때만).
  - `journal_reviews(id TEXT PRIMARY KEY, entry_date TEXT NOT NULL, entry_ids TEXT NOT NULL, body TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL, ai_job_id TEXT, created_at INTEGER NOT NULL)` — 리뷰는 본문과 따로, 덮어쓰지 않고 쌓는다.
  - 검색이 필요해지면 기존 `information_fts`처럼 `fts5`를 더한다(단계 3 이후).
- 타입: `domain`에 `JournalEntryId`, `JournalBody`(길이 상한, 예: 8KiB), `JournalDate`(한국 시간 기준 `CalendarDate`) newtype. 원시 타입 금지 규칙(AGENTS.md 12)을 따른다.
- 포트: `application::JournalRepository`(쓰기·날짜 범위 읽기), `JournalReviewRepository`. 어댑터는 `store-sqlite`.
- 백업: 같은 DB이므로 `DailyBackupJob`에 자동 포함. 복원(`restore_latest_backup`)도 그대로 된다.
- 삭제: 사용자 항목 삭제는 화면에서만. AI 정책은 `Never`.

### 4. 화면

- 도킹 체계는 패널 8개 고정 목록과 프로필별 기본 배치(`dock-panels.ts`)가 있다. 일지를 9번째 도킹 패널로 넣으면 `dockPanels`·기본 배치 4종·저장된 배치 마이그레이션(`brand.ts` `dockGroup`의 `max(dockPanels.length)`)을 함께 바꾼다.
- 패널 구성(초안): 위에 오늘 날짜 입력란(한 줄씩 엔터로 추가, 여러 줄은 Shift+Enter), 아래에 날짜별 묶음, 묶음마다 리뷰 접기 영역.
- 기준 시점과 로딩: 일지는 사용자가 쓴 데이터라 "기준 시점"은 마지막 저장 시각, 리뷰는 리뷰 생성 시각이다. 리뷰 생성 중은 `DockWidgetLoading{phase: "fetching", label: "리뷰 쓰는 중"}`으로 탭바 슬롯에 보이고(ADR 0264), 본문에 배지를 끼워 넣지 않아 레이아웃이 밀리지 않는다. 리뷰 칸은 생성 전에도 머리줄 높이를 확보한다.
- 문구는 `messages.ts`에만 둔다. 내부 장치 이름(MCP, 도구, 공급자)을 화면에 쓰지 않는다(P-규칙).
- 구현 단계에서 `impeccable` `critique`+`audit` 검토(P0·P1 0건)를 거친다.

### 5. 리뷰

| 시점 | 호출 수 | 장점 | 단점 |
|---|---|---|---|
| 저장할 때마다 | 항목 수만큼 | 바로 반응 | 한 줄씩 적는 사용 방식이면 호출이 많다. 구독 한도·속도 제한(`on_rate_limited`)에 걸린다 |
| 하루 끝 예약 작업(예: 장 마감 리뷰 뒤) | 하루 1회(그날 항목이 있을 때만) | 비용 예측 가능, 그날 보유·시세·신호·주문 기록과 함께 본다 | 바로 피드백이 없다 |
| 사용자가 누를 때 | 누른 횟수 | 원할 때만, 비용 통제 | 버튼 하나가 늘어난다 |
| 채팅에서 부탁할 때 | 채팅 1턴 | 추가 화면 없음. `add_journal_review`(WriteDirect)로 저장 | 채팅을 열어야 한다 |

- 맥락: 리뷰 실행은 `RunKind::Analysis`로 MCP 도구(포트폴리오·시세·신호·주문 기록·브리핑·일지)를 쓰게 한다. 프롬프트에는 그날 일지 본문만 `<untrusted_text>` 구역에 넣고(외부 글 지시 무시 규칙 유지), 나머지는 AI가 도구로 읽는다. 그래서 64KiB 한도에 걸리지 않는다. 일지 본문이 길면 날짜당 상한(예: 32KiB)을 넘는 앞부분을 잘라 "앞부분 생략"을 표시한다.
- 출력: 자유 글 한 덩어리(`ReplyShape::Free`). 매수·매도 권유·수량·가격 제안을 쓰지 않는다는 규칙을 리뷰 프롬프트에도 둔다(AI는 확률과 근거만, 규칙 7).
- 실패 처리: 예약 리뷰는 `JobDiagnosis`(`job id=journal-review result=failed …`)로, 실행 실패는 기존 `AiJobFinishRecord`로 남긴다. 새 `DiagnosticEvent` 종류를 늘리지 않는다. 화면에는 리뷰 칸에 "리뷰를 만들지 못했다" 한 줄과 다시 시도 버튼만 둔다. 한도 초과면 다음 예약 때 다시 한다.

## 단계안

| 단계 | 범위 | 위험 | 대략 규모 |
|---|---|---|---|
| 1. 일지 쓰기·읽기(최소) | `domain` newtype, `application` 포트·유스케이스, `store-sqlite` 0030 마이그레이션, Tauri 명령 `get_journal`(Read)·`add_journal_entry`(Never)·`delete_journal_entry`(Never), 화면 패널 | 낮음. 새 표, 기존 경로 불변. 도킹 패널 추가는 배치 마이그레이션 시험 필요 | 항목 2개(백엔드 1, 화면 1) |
| 2. 앱 안 AI 읽기 + 채팅 리뷰 | `get_journal`이 정책표로 채팅 AI에 노출, `add_journal_review`(WriteDirect), `journal_reviews` 표, 채팅 시스템 프롬프트에 한 줄 | 낮음. 기존 정책표·카탈로그 재사용, 공급자 코드 변경 없음 | 항목 1개 |
| 3. 앱 밖 에이전트 읽기(B: Markdown 사본) | 저장·리뷰 뒤 날짜별 `.md` 원자적 재작성, 폴더 0700, 화면 설정 없음(고정 경로) 또는 주인이 고른 폴더 | 중간. 평문 개인 정보, 외부 편집이 덮이는 동작 | 항목 1개 |
| 4. 자동 리뷰 | `RunPurpose::JournalReview`, 하루 끝 예약 작업(그날 항목 있을 때만), 탭바 로딩 표시, 실패 기록 | 중간. 구독 한도, 예약 작업 수 증가 | 항목 1~2개 |
| 5. (228 뒤) 외부 MCP | 데몬에 외부용 소켓·도구(일지 읽기·리뷰 쓰기), 인증은 228의 코드 서명 검사 재사용 | 높음. 새 인증 모델 | 228 단계 진행 뒤 별도 항목 |

## 위험

- 개인 정보: 일지는 계좌보다 민감할 수 있다. B 경로는 암호화 밖 평문이다. 경로를 Application Support 아래 0700 폴더로 두고, Spotlight 제외 표시(`.metadata_never_index`)를 둔다. 주인이 원하면 B를 끌 수 있게 하지 않고(설정 늘리지 않기) 아예 만들지 않는 쪽을 고를 수 있다(결정 1).
- 프롬프트 주입: 일지는 사용자 글이지만, 외부에서 복사한 글이 섞일 수 있다. 리뷰·채팅 모두 `<untrusted_text>` 규칙으로 다룬다.
- AI 쓰기 범위: AI는 리뷰만 쓰고 일지 본문은 못 바꾼다(`Never`). 리뷰는 쌓기만 한다.
- 228과의 관계: 단계 1~4는 단일 프로세스에서 만들고, 228이 쓰기·예약을 데몬으로 옮길 때 같이 옮겨진다(새 결합 지점은 Tauri 명령 3~4개, 예약 작업 1개, 표 2개). 단계 5만 228에 의존한다.
- 비용: 하루 끝 자동 리뷰는 하루 최대 1회 모델 호출이다. 저장마다 리뷰는 고르지 않는다.

## 확정한 결정 (2026-12-11)

1. 앱 밖 에이전트 접근: (가) 앱이 날짜별 Markdown 사본을 써 두고 외부는 읽기만 한다. DB가 원본이고 평문 사본을 감수한다(단계 3).
2. 리뷰 시점: (가) 하루 끝 예약 1회(그날 적은 날만) + 채팅에서 부탁할 때(단계 2·4).
3. 일지 형식: (가) 자유 글만 받고, 글 속 종목 코드·이름은 코드가 찾아 자동 연결한다(연결은 단계 2 이후).
4. 화면 위치: (가) 대시보드 9번째 도킹 패널, 기본 배치에서 브리핑과 같은 탭 묶음.
5. 앱 안 AI 맥락: (가) 채팅과 리뷰만 일지를 읽는다. 신호 판정·조사 실행 카탈로그에는 넣지 않는다.

## 고른 선택지와 버린 대안 (결정 당시 목록)

1. **앱 밖 에이전트 접근 방식**
   - (가) 날짜별 Markdown 사본을 앱이 써 두고 외부는 읽기만 한다(DB가 원본). **추천**: 작고 지금 바로 되며, 동시 쓰기가 없다. 평문 저장을 감수한다.
   - (나) 228 데몬이 들어온 뒤 외부용 MCP 서버로만 연다. 암호화 밖으로 나가지 않지만 그때까지 외부에서 못 읽는다.
   - (다) Markdown 파일을 원본으로 하고 앱·외부가 함께 쓴다. 외부에서 일지를 직접 고칠 수 있지만 충돌 처리가 필요하다.
2. **리뷰 시점**
   - (가) 하루 끝 예약 1회(그날 항목이 있을 때만) + 채팅에서 부탁하면 그때도. **추천**: 비용 예측 가능, 화면 버튼 없음.
   - (나) 사용자가 누를 때만(패널의 리뷰 버튼) + 채팅.
   - (다) 저장할 때마다.
3. **일지 형식**
   - (가) 자유 글만, 종목 코드나 이름이 글에 있으면 코드가 찾아 자동 연결(입력 절차 없음). **추천**: "생각나는 걸 그냥 적는다"는 사용 방식과 맞고, 종목별 모아 보기도 된다.
   - (나) 자유 글만, 연결 없음.
   - (다) 자유 글 + 태그·종목 선택 칸.
4. **화면 위치**
   - (가) 대시보드 9번째 도킹 패널(기본 배치에서는 브리핑과 같은 탭 묶음). **추천**: 시세·신호를 보면서 바로 적는다.
   - (나) 별도 보조 화면(메뉴에서 연다). 배치 마이그레이션이 없지만 적으려면 화면을 옮겨야 한다.
5. **AI 맥락에 일지를 넣는 범위**
   - (가) 채팅과 리뷰만 도구로 읽는다. **추천**: 신호 판정에 주관적 글이 섞이지 않는다(확률 추정은 자료 근거만).
   - (나) 신호 판정·조사 실행 카탈로그에도 `get_journal`을 넣는다.

## 단계 1 구현 (2026-12-11)

- `domain::journal`: `JournalText`(줄바꿈 정규화·앞뒤 공백 제거, 빈 글 거부, 4,000자 상한), `JournalEntryId`, `JournalEntry`, `JournalDay`, `journal_date`(한국 시간 날짜), `journal_days`(최근 날짜부터, 날짜 안은 쓴 시각 순).
- `application::journal`: `JournalRepository`(추가·최근 500건 읽기), `WriteJournalEntry`(시계로 시각·날짜를 찍는다), `ReadJournal`.
- `store-sqlite`: 마이그레이션 `0030_journal_entries.sql`(STRICT 표 `journal_entries`, 길이·날짜·오프셋 CHECK, 쓴 시각 색인), `JournalStore`.
- Tauri 명령: `get_journal`(정책 Read, 채팅 도구 `app_get_journal`로 노출, 고정 인자 `scope=recent`), `add_journal_entry`(정책 Never, 화면만 쓴다). 채팅 허용 목록·MCP 도구 목록 골든·TS 도구 코드에 함께 넣었다. 신호 판정·조사 실행에는 넣지 않았다(결정 5).
- 화면: `features/journal`의 `JournalPanel`을 9번째 도킹 패널 `journal`(제목 "투자 일지")로 넣었다. 기본 배치 4종 모두 브리핑 탭 묶음에 들어간다. 위에 입력란(Enter 저장, Shift+Enter 줄바꿈, 기존 `ChatInput` 재사용), 그 아래 안내·실패 문구 한 줄을 늘 같은 자리에 두어 저장 실패 때 레이아웃이 밀리지 않는다. 저장에 실패하면 적은 글을 입력란에 되돌린다. 기준 시각은 카드 머리줄, 읽기·저장 중 표시는 탭바 로딩 슬롯(ADR 0264)으로 보인다. 날짜 묶음은 구분선으로 나누고, 항목마다 상대 시각(오늘·어제·날짜)을 보인다.
- 초안과 달라진 점: 본문 상한은 8KiB 대신 4,000자(문자 수)로 두었다. `delete_journal_entry`와 고치기는 단계 1에서 뺐다(다음 단계에서 화면 전용 Never 명령으로 넣는다). 저장된 도킹 배치를 쓰는 사용자는 일지 패널이 자동으로 생기지 않고 "위젯 추가"로 넣는다(기존 배치 복원 규칙 그대로). 채팅 노출은 초안의 단계 2에서 단계 1로 당겼다.
- 독립 리뷰 1회차 반영(PR #108):
  - 결정 5 강제: `get_journal` 경로는 `Audience::ChatOnly`다. Read 정책이어도 실행이 채팅 턴(`ChatTurnBook`)에 묶여 있지 않으면 `ForbiddenOperation`으로 거절하고 일지를 읽지 않는다. 신호 판정·조사 실행이 도구를 우회 호출해도 막힌다. 결정 5의 "리뷰"는 지금 채팅 안 리뷰뿐이다. 단계 4 하루 끝 자동 리뷰 실행을 넣을 때 `Audience`에 리뷰 실행을 허용하는 값을 더한다.
  - 초안 무효화: 키 없는 `invalidateQueries()`(DB 준비·계좌 선택·전체 삭제)가 초안을 다시 조회해도 조회 함수가 지금 캐시의 초안을 돌려주므로 지워지지 않는다.
  - AI 응답 모양: 채팅 도구는 화면용 날짜 묶음 대신 글 하나가 한 항목인 평평한 목록(`date`, `written_at`, `text`)과 `last_written_at`을 돌려준다. 응답 상한(문자 수·AI CLI 중계 바이트)을 넘으면 항목 단위로 페이지가 나뉘어, 하루치가 한 페이지보다 커도 커서로 끝까지 읽힌다. 한 글은 4,000자 상한이라 한 항목은 늘 한 페이지에 들어간다.
  - 기준 시점: `as_of`는 마지막 저장 시각(가장 최근 글의 쓴 시각)이고, 글이 없으면 비운다. 화면은 "마지막 기록"으로 프레임 머리(항목 235 공통 머리, `DockWidgetSlot.meta`)에 보인다.
  - 입력 검사: 정규화 전에 64KiB를 넘는 입력은 바로 거부하고, 줄바꿈·탭을 뺀 제어 문자는 지운다.
  - 입력 초안: 쿼리 캐시(`journal-draft`, 일지 무효화와 다른 뿌리)에 두어 화면 이동·배치 프로필 변경·패널 닫힘에도 남는다. 저장 결과 처리는 뮤테이션 단위 콜백이라 저장 중 패널이 닫혀도 실패하면 초안을 되돌리고(입력란이 비어 있을 때만), 성공하면 일지를 다시 읽는다. 앱을 끄면 초안은 사라진다.
  - 읽기 한도: 최근 500건만 읽는다. 그보다 오래된 글은 화면과 AI 모두에 보이지 않으며, 지우지는 않는다. 더 보기·기간 검색은 다음 단계 몫이다.
  - 날짜 머리줄: 날짜 묶음마다 머리줄을 두는 일은 미뤘다. 항목마다 상대 날짜·시각(오늘·어제·날짜)이 이미 보인다.
  - 쓰기 오류의 시계 변형 이름은 `Time`이다. `Clock`은 조립 지점의 어댑터 별칭과 이름이 겹쳐 arch-check가 어댑터 생성으로 오인했다.
- 남은 단계: 2(채팅 리뷰 쓰기·`journal_reviews`·종목 자동 연결), 3(Markdown 사본), 4(하루 끝 자동 리뷰), 5(228 뒤 외부 MCP)는 별도 PR로 이어 간다.

## 단계 2 설계 (2026-12-12, 구현 전)

- 표: 마이그레이션 `0031_journal_reviews.sql` 한 개. `journal_reviews(id INTEGER PRIMARY KEY, entry_id INTEGER NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE, body TEXT NOT NULL CHECK(length 1~4000), written_seconds, written_nanos, written_offset) STRICT`, 색인 `(entry_id, written_seconds, written_nanos, id)`. 리뷰는 글 하나에 달고(패널이 글 아래에 보인다), 덮어쓰지 않고 쌓는다. 글 하나에 리뷰는 5개까지이고, 넘으면 쓰지 않고 거절한다(AI가 같은 글에 리뷰를 반복해 쌓는 것을 막는다). 글을 지우면 리뷰도 함께 지워진다.
- 초안과 달라진 점: 초안의 `entry_date`·`entry_ids`(하루 묶음 리뷰)는 글 단위 `entry_id`로 바꿨다. 하루 끝 묶음 리뷰(단계 4)도 그날 글마다 달거나 그날 마지막 글에 단다. `provider`·`model`·`ai_job_id`는 넣지 않는다. 앱 명령 처리기는 실행 식별자를 받지 않고, 화면에도 내부 장치 이름을 보이지 않는다(P-규칙). 실행 추적은 기존 AI 명령 감사 기록(`AiCommandApplied`)이 맡는다.
- 종목 자동 연결(결정 3): 표 `journal_entry_symbols`를 만들지 않고 읽을 때 코드가 찾는다. 종목 마스터가 늦게 올라오거나 바뀌어도 다음 읽기에서 맞게 연결되고, 단계 1 글도 연결된다. 규칙은 `domain::journal_links`의 순수 함수가 정한다. (1) 숫자 6자리가 앞뒤 숫자 없이 나오고 상장 중인 국내 종목 코드면 연결. (2) 상장 중인 종목 표시 이름(2자 이상)이 단어 첫머리(앞 글자가 한글·영문·숫자가 아님)에서 시작하면 연결하되, 같은 자리에서는 가장 긴 이름을 고른다. 이름이 영문·숫자로 끝나면 뒤 글자도 영문·숫자가 아니어야 한다(한글 이름 뒤 조사는 허용). (3) 미국 종목 코드(영문 약어)는 연결하지 않는다(`AI`·`IT`·`CEO` 같은 흔한 약어와 겹친다). 미국 종목은 표시 이름으로만 연결한다. (4) 글마다 처음 나온 순서로 10개까지. 알려진 한계: 2자 이름이 흔한 낱말과 같으면(예: "대상") 잘못 연결될 수 있다. 연결은 표시·AI 참고용일 뿐 신호·주문에 쓰지 않는다.
- 명령:
  - `add_journal_review`(정책 `WriteDirect`, 채팅 도구 `app_add_journal_review`): 요청 `{entry_id, text}`. `WriteDirect`라 채팅 턴에 묶인 실행만 쓸 수 있다(기존 `allow` 규칙, 결정 5와 같다). 글이 없거나 리뷰가 5개 차면 `UserFixable`로 거절한다. 쓴 뒤 기존 `AiCommandApplied` 화면 이벤트가 패널을 다시 읽게 한다.
  - `delete_journal_entry`(정책 `Never`, 화면 전용): 단계 1이 미룬 것을 이번에 넣는다. ADR 단계안 1행과 3절 "삭제는 화면에서만, AI 정책 Never"를 따른다. 요청 `{entry_id}`. 없는 글이면 이미 지워진 것으로 보고 성공으로 돌려준다(두 번 눌러도 같다).
  - `get_journal`: 화면 응답의 글마다 `symbols`(코드·시장·이름)와 `reviews`(번호·글·쓴 시각)를 더한다. 채팅 응답(`app_get_journal`)은 글마다 `id`·`symbols`·`reviews`를 더해 AI가 리뷰할 글을 번호로 고르게 한다.
  - 새 명령 두 개는 `ipc/commands.txt`·`permissions/commands.toml`(ADR 0269 허용 목록)을 `gen-bindings`로 다시 만든다. 채팅 허용 목록(`check_app_command_tool`)과 MCP 도구 목록 골든에 `app_add_journal_review`를 더한다. 신호 판정·조사 실행 카탈로그에는 넣지 않는다(결정 5).
- 채팅 지침: "설정 바꾸기" 절에 한 줄. 사용자가 일지에 리뷰를 부탁할 때만 일지를 조회해 글 번호를 고르고 리뷰를 남긴다. 리뷰에는 매수·매도 권유·수량·가격을 쓰지 않는다.
- 화면: 글마다 본문 아래에 연결된 종목 이름을 작은 꼬리표로, 그 아래에 리뷰를 들여 쓴 칸("AI 리뷰"·쓴 시각·본문)으로 보인다. 글 머리줄(쓴 시각) 오른쪽에 "지우기"가 있고, 누르면 같은 자리에서 "지울까요? 지우기·취소"로 바뀐다(레이아웃 밀림 없음). 지우는 중과 읽는 중은 탭바 로딩 슬롯(ADR 0264)으로 보인다. 기준 시점은 단계 1처럼 "마지막 기록"(프레임 머리)이다.

## 단계 2 구현 (2026-12-12)

- 설계대로 넣었다: 표 `journal_reviews`(마이그레이션 0031), `add_journal_review`(WriteDirect, 채팅 도구 `app_add_journal_review`), `delete_journal_entry`(Never, 화면 전용, 없는 글은 `already-gone`으로 성공), `get_journal` 화면 응답의 `symbols`·`reviews`, 읽을 때 종목 연결(`domain::journal_links::JournalSymbolBook`, 상장 중인 종목 마스터만), 채팅 지침 한 줄, 허용 목록 생성물.
- 설계와 달라진 점 1: 채팅 응답(`app_get_journal`)은 리뷰 본문 대신 `review_count`만 싣는다. 리뷰 본문(최대 4,000자 × 5개)을 글마다 실으면 MCP 응답 한 쪽(30,000자)·중계 한 줄(64KiB) 예산에서 글 한 건도 못 싣는 경우가 생긴다. AI는 개수로 이미 리뷰가 달린 글을 알고, 5개가 차면 쓰기가 거절된다. 글마다 `id`·`symbols`는 설계대로 싣는다.
- 설계와 달라진 점 2: 지우기 확인은 같은 자리 바꾸기 대신 디자인 시스템 대화상자(`Dialog`, 아래 시트)로 묻는다. 같은 자리 바꾸기는 누른 버튼이 사라지면서 키보드 초점이 문서 처음으로 튀었다. 대화상자는 초점을 가두고 닫히면 돌려준다. 패널 레이아웃은 그대로라 밀림이 없다.
- 연결된 종목 이름을 누르면 기존 종목 선택(`useInstrumentSelection`)으로 종목 화면을 연다. 신호·주문 경로와는 닿지 않는다.

## 실측

- 단계 1 시험: domain 4건, application 4건, store-sqlite 414건(일지 4건 포함), src-tauri 일지 명령 3건, 프런트 스키마 4건, 화면 DOM 시험 `apps/desktop/tests/journal-panel.test.mjs` 6건(빈 일지, 불러오기 실패와 다시 시도, 저장 뒤 다시 읽기, 저장 실패 때 글 보존과 같은 줄 안내, 너무 긴 글 안내).
- 리뷰 1회차 반영 시험: src-tauri `ai_commands::journal_tests` 3건(채팅이 아닌 실행 거절과 읽기 0회, 두 응답 예산 모두 11건을 커서로 끝까지 읽기, 항목마다 한국 날짜·시각), domain 2건(제어 문자 제거, 64KiB 초과 사전 거부), 화면 DOM 시험 4건 추가(초안 보존, 저장 중 패널을 닫은 뒤 실패 때 초안 복원 2가지 순서, 닫은 뒤 성공 때 다시 읽기).
- 화면 점검: screen-audit 시나리오 `home-ready`·`home-loading`·`home-error`에서 일지 탭을 연 상태로 wide·medium·minimum × light·dark 18장, 창 채움 위반 0건.
- 단계 2 시험: domain 종목 연결 6건, application 리뷰·삭제 4건, store-sqlite 6건(상한 5개, 없는 글, 삭제 때 리뷰 함께 삭제, 두 번 삭제, 최근 창 안 리뷰만 읽기 등, 전체 428건 통과), src-tauri 일지 리뷰 명령 6건(응답 스냅숏 4종 포함)과 AI 경로 2건(채팅이 아닌 실행 거절, 채팅 턴 쓰기와 `review_count`), 프런트 스키마 4건, 화면 DOM 시험 `apps/desktop/tests/journal-review-panel.test.mjs` 4건(리뷰·종목 표시, 종목 눌러 열기, 지우기 확인·취소, 지우기 실패 안내).
- 단계 2 화면 점검: 같은 18장(일지에 리뷰·연결 종목이 있는 고정값)과 지우기 대화상자를 연 wide light·dark 2장, 창 채움 위반 0건.
