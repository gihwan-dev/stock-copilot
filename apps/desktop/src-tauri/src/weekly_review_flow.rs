use std::fmt::Write as _;
use std::sync::Arc;

use application::{
    AiEvent, AiEventStream, AiProvider, AiRunId, AiUsage, AnalysisFailure, Clock, GetPortfolioView,
    GetScorecard, GetScorecardError, IsolationCheck, ModelSelection, PortError, PortErrorKind,
    PrinciplesRepository, ReadEndpoint, ReasoningEffort, RetryDelay, RunInput, RunPurpose, RunSpec,
    RunWeeklyReview, ScorecardObservationRepository, ScorecardRefresh, ScorecardSelection,
    SettingsRepository, StoredView, StoredWeeklyFinding, SystemFailure, SystemPort,
    SystemPortError, UnavailableCause, WeeklyFindings, WeeklyReviewError, WeeklyReviewInputs,
    WeeklyReviewNarrator, WeeklyReviewRun, WeeklyReviewSource, WriteCompleted,
};
use domain::{
    Allocation, InvestmentPrinciples, InvestorProfile, KnownMarket, MasterInstrument,
    MasterInstrumentFacts, Policy, PolicySecurityFacts, PolicyViolation, PortfolioValuation,
    SectorAssignments, SyncOutcome, Timestamp, UntrustedText,
};
use scheduler::{JobError, WeeklyReviewJobOutcome};
use store_sqlite::SqliteRepositories;
use tauri::{AppHandle, Manager, Runtime};

use crate::holdings_link::InstrumentDirectory;
use crate::ports::{PortTypes, Ports};
use crate::sector_classes::SectorClasses;

fn unavailable_port(endpoint: ReadEndpoint) -> PortError {
    PortError::new(
        endpoint,
        application::HttpStatus::NotReceived,
        PortErrorKind::Unavailable {
            cause: UnavailableCause::ServerError,
            retry: RetryDelay::Unknown,
        },
    )
}

fn holding_masters(
    valuation: &PortfolioValuation,
    directory: Option<&InstrumentDirectory>,
) -> Vec<MasterInstrument> {
    let Some(lookup) = directory else {
        return Vec::new();
    };
    valuation
        .holdings()
        .iter()
        .filter_map(|valued| {
            let instrument = valued.instrument();
            let market = KnownMarket::try_from_market(&instrument.market()).ok()?;
            let id = lookup.instrument_of(market, instrument.symbol())?;
            lookup.master(&id)
        })
        .collect()
}

async fn load_weekly_valuation<P: PortTypes>(
    ports: &Ports<P>,
) -> Result<PortfolioValuation, PortError> {
    let accounts = ports.saved_accounts.current();
    if accounts.is_empty() {
        return Err(unavailable_port(ReadEndpoint::Holdings));
    }
    let query = GetPortfolioView::new(ports.portfolios.as_ref(), ports.market_data.as_ref());
    let mut selected = None;
    for account in &accounts {
        let view = query
            .execute(account)
            .await
            .map_err(|_error| unavailable_port(ReadEndpoint::Holdings))?;
        let StoredView::Recorded(snapshot) = view else {
            continue;
        };
        match snapshot.outcome() {
            SyncOutcome::Complete(value) | SyncOutcome::Partial(value) => {
                if selected.is_none() {
                    selected = Some(value.clone());
                }
            }
            SyncOutcome::Failed | SyncOutcome::AccessBlocked => {
                return Err(unavailable_port(ReadEndpoint::Holdings));
            }
        }
    }
    selected.ok_or_else(|| unavailable_port(ReadEndpoint::Holdings))
}

pub(crate) async fn build_policy_inputs<P: PortTypes>(
    ports: &Ports<P>,
    repositories: &SqliteRepositories,
    directory: Option<&InstrumentDirectory>,
    sectors: Option<&SectorClasses>,
) -> Result<WeeklyReviewInputs, PortError> {
    let valuation = load_weekly_valuation(ports).await?;
    let masters = holding_masters(&valuation, directory);
    let facts = if masters.is_empty() {
        PolicySecurityFacts::default()
    } else {
        MasterInstrumentFacts::try_new(masters.clone())
            .map_err(|_error| unavailable_port(ReadEndpoint::Holdings))?
            .policy_security_facts()
    };
    let assignments = match sectors {
        Some(service) if !masters.is_empty() => service
            .assignments(&masters)
            .await
            .ok_or_else(|| unavailable_port(ReadEndpoint::Holdings))?,
        _ => SectorAssignments::default(),
    };
    let profile = repositories
        .profile()
        .await
        .map_err(|_error| unavailable_port(ReadEndpoint::Holdings))?
        .unwrap_or_else(InvestorProfile::default);
    let principles = repositories
        .principles()
        .await
        .map_err(|_error| unavailable_port(ReadEndpoint::Holdings))?
        .unwrap_or_else(InvestmentPrinciples::default);
    let base_policy = Policy::new(profile);
    let concentration = domain::Concentration::new(&Allocation::new(&valuation, &assignments));
    let policy = principles.apply(base_policy, &concentration);
    Ok(WeeklyReviewInputs {
        valuation,
        assignments,
        facts,
        policy,
    })
}

struct AppWeeklyReviewSource<'a, R: Runtime, P: PortTypes> {
    app: &'a AppHandle<R>,
    ports: &'a Ports<P>,
    repositories: &'a SqliteRepositories,
}

impl<R: Runtime, P: PortTypes> WeeklyReviewSource for AppWeeklyReviewSource<'_, R, P> {
    async fn inputs(&self) -> Result<WeeklyReviewInputs, PortError> {
        let directory = self.app.try_state::<InstrumentDirectory>();
        let sectors = self.app.try_state::<Arc<SectorClasses>>();
        build_policy_inputs(
            self.ports,
            self.repositories,
            directory.as_deref(),
            sectors.as_deref().map(Arc::as_ref),
        )
        .await
    }
}

struct AppScorecardRefresh<'a, R, C> {
    repository: &'a R,
    clock: &'a C,
}

impl<R: ScorecardObservationRepository, C: Clock> ScorecardRefresh
    for AppScorecardRefresh<'_, R, C>
{
    async fn refresh(&self) -> Result<WriteCompleted, SystemPortError> {
        match GetScorecard::new(self.repository, self.clock)
            .execute(ScorecardSelection::All)
            .await
        {
            Ok(_) => Ok(WriteCompleted),
            Err(GetScorecardError::Storage(error)) => Err(error),
            Err(GetScorecardError::Calculation(_)) => Err(SystemPortError::new(
                SystemPort::Repository,
                SystemFailure::InvalidData,
            )),
        }
    }
}

fn describe_finding(finding: &PolicyViolation) -> String {
    match StoredWeeklyFinding::from(finding) {
        StoredWeeklyFinding::InstrumentCap(symbol) => {
            format!("한 종목 비중 상한 초과: {}", symbol.as_str())
        }
        StoredWeeklyFinding::InstrumentWarning(symbol) => {
            format!("한 종목 비중 주의: {}", symbol.as_str())
        }
        StoredWeeklyFinding::SectorCap(sector) => {
            format!("업종 비중 상한 초과: {}", sector.as_str())
        }
        StoredWeeklyFinding::ExcludedSector(sector) => {
            format!("제외 업종 보유: {}", sector.as_str())
        }
        StoredWeeklyFinding::ExcludedType(kind) => format!("제외 유형 보유: {kind:?}"),
        StoredWeeklyFinding::ExcludedNonCommonShare => String::from("보통주 외 종목 보유"),
        StoredWeeklyFinding::SectorUnassignedHoldings(count) => {
            format!("업종 미분류 보유 종목 {}건", count.as_u32())
        }
        StoredWeeklyFinding::MinimumCash => String::from("최소 현금 비중 미달"),
        StoredWeeklyFinding::ConcentrationWarning => String::from("분산 부족 주의"),
        StoredWeeklyFinding::ConcentrationUnavailable => String::from("분산 지표 계산 불가"),
        StoredWeeklyFinding::UnresolvedPrinciples => String::from("확인되지 않은 투자 원칙 존재"),
        StoredWeeklyFinding::ValuationUnavailable => String::from("보유 평가 계산 불가"),
    }
}

fn weekly_prompt(
    findings: &WeeklyFindings,
) -> Result<application::AnalysisPrompt, application::PromptError> {
    let mut prompt = String::from(
        "주간 보유 자산 점검 결과를 한국어로 2~4문장으로 요약하라. 매매 방향·수량·가격을 제안하거나 새로운 숫자를 만들지 말고, 코드가 확인한 점검 항목과 다음 주에 확인할 점만 간결하게 정리하라.\n<untrusted_text>\n",
    );
    match findings {
        WeeklyFindings::Checked(list) if list.is_empty() => {
            prompt.push_str("- 현재 확인된 쏠림이나 원칙 위반이 없습니다.\n");
        }
        WeeklyFindings::Checked(list) => {
            for item in list {
                let _written = writeln!(prompt, "- {}", describe_finding(item));
            }
        }
        WeeklyFindings::Unavailable(reason) => {
            let _written = writeln!(prompt, "- 점검 불가 사유: {}", describe_finding(reason));
        }
    }
    prompt.push_str("</untrusted_text>");
    application::AnalysisPrompt::try_new(&prompt)
}

pub(crate) struct AiWeeklyReviewNarrator<'a, A> {
    ai: &'a A,
    at: Timestamp,
}

impl<'a, A: AiProvider> AiWeeklyReviewNarrator<'a, A> {
    pub(crate) const fn new(ai: &'a A, at: Timestamp) -> Self {
        Self { ai, at }
    }
}

const fn check_first_event(first: Option<&AiEvent>) -> Result<(), AnalysisFailure> {
    match first {
        Some(AiEvent::IsolationChecked(IsolationCheck::Passed)) => Ok(()),
        Some(AiEvent::RateLimited { .. } | AiEvent::Quota(AiUsage::Waiting(_))) => {
            Err(AnalysisFailure::Interrupted)
        }
        Some(AiEvent::McpUnavailable) | None => Err(AnalysisFailure::Unavailable),
        Some(
            AiEvent::IsolationChecked(IsolationCheck::Rejected(_))
            | AiEvent::TextDelta(_)
            | AiEvent::ToolCall { .. }
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::ActualModel(_)
            | AiEvent::ModelRerouted(_)
            | AiEvent::Quota(AiUsage::Available(_) | AiUsage::Unknown)
            | AiEvent::Unknown(_),
        ) => Err(AnalysisFailure::Rejected),
    }
}

pub(crate) async fn analysis_reply<A: AiProvider>(
    ai: &A,
    spec: RunSpec,
) -> Result<String, AnalysisFailure> {
    let mut stream = ai
        .run(spec)
        .await
        .map_err(|_error| AnalysisFailure::Unavailable)?;
    let first = stream
        .next()
        .await
        .map_err(|_error| AnalysisFailure::Unavailable)?;
    check_first_event(first.as_ref())?;
    let mut body = String::new();
    while let Some(event) = stream
        .next()
        .await
        .map_err(|_error| AnalysisFailure::Unavailable)?
    {
        match event {
            AiEvent::TextDelta(delta) => body.push_str(delta.as_untrusted_str()),
            AiEvent::RateLimited { .. } | AiEvent::Quota(AiUsage::Waiting(_)) => {
                return Err(AnalysisFailure::Interrupted);
            }
            AiEvent::IsolationChecked(IsolationCheck::Rejected(_)) => {
                return Err(AnalysisFailure::Rejected);
            }
            AiEvent::McpUnavailable => return Err(AnalysisFailure::Unavailable),
            AiEvent::IsolationChecked(IsolationCheck::Passed)
            | AiEvent::ToolCall { .. }
            | AiEvent::WebSearch { .. }
            | AiEvent::TokenUsage(_)
            | AiEvent::ActualModel(_)
            | AiEvent::ModelRerouted(_)
            | AiEvent::Quota(AiUsage::Available(_) | AiUsage::Unknown)
            | AiEvent::Unknown(_) => {}
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(AnalysisFailure::Rejected);
    }
    Ok(trimmed.to_owned())
}

impl<A: AiProvider> WeeklyReviewNarrator for AiWeeklyReviewNarrator<'_, A> {
    async fn narrate(&self, findings: &WeeklyFindings) -> Result<UntrustedText, AnalysisFailure> {
        let prompt = weekly_prompt(findings).map_err(|_error| AnalysisFailure::Rejected)?;
        let id = AiRunId::try_new(&format!("weekly-review-{}", self.at.utc_seconds().as_i64()))
            .map_err(|_error| AnalysisFailure::Rejected)?;
        let spec = RunSpec::new(
            id,
            RunInput::Analysis(prompt),
            ModelSelection::Default,
            ReasoningEffort::Default,
            RunPurpose::WeeklyReview,
        );
        let reply = analysis_reply(self.ai, spec).await?;
        UntrustedText::try_new(&reply).map_err(|_error| AnalysisFailure::Rejected)
    }
}

pub async fn run_weekly_review<R: Runtime, P: PortTypes>(
    app: &AppHandle<R>,
    repositories: &SqliteRepositories,
    now: Timestamp,
) -> Result<WeeklyReviewJobOutcome, JobError> {
    let ports = app
        .try_state::<Ports<P>>()
        .ok_or_else(|| JobError::PortUnavailable(String::from("ports")))?;
    let source = AppWeeklyReviewSource {
        app,
        ports: &ports,
        repositories,
    };
    let scorecards = AppScorecardRefresh {
        repository: repositories,
        clock: ports.clock.as_ref(),
    };
    let narrator = AiWeeklyReviewNarrator::new(ports.ai_provider.as_ref(), now);
    let outcome = RunWeeklyReview {
        source: &source,
        scorecards: &scorecards,
        narrator: &narrator,
        cards: repositories,
        clock: ports.clock.as_ref(),
    }
    .execute_scheduled()
    .await
    .map_err(|error| match error {
        WeeklyReviewError::Cards(storage) => JobError::StorageFailure(format!("{storage:?}")),
        WeeklyReviewError::Time(time) => JobError::ExecutionFailed(format!("weekly_time:{time:?}")),
        WeeklyReviewError::Inputs(port) => {
            JobError::ExecutionFailed(format!("weekly_inputs:{port:?}"))
        }
    })?;
    match outcome {
        WeeklyReviewRun::NotDue => Ok(WeeklyReviewJobOutcome::NotDue),
        WeeklyReviewRun::AlreadyDone(_) => Ok(WeeklyReviewJobOutcome::AlreadyDone),
        WeeklyReviewRun::Saved(card) => {
            let count = match &card.findings {
                WeeklyFindings::Checked(list) => u32::try_from(list.len()).ok().unwrap_or(u32::MAX),
                WeeklyFindings::Unavailable(_) => 1,
            };
            Ok(WeeklyReviewJobOutcome::Saved { findings: count })
        }
    }
}
