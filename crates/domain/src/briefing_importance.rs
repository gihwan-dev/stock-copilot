use rust_decimal::Decimal;

use crate::{Ratio, RatioQuotient, UntrustedText};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BriefingImportance {
    Warning,
    Caution,
    Reference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BriefingCauseKind {
    Disclosure,
    Inquiry,
    ExDividend,
    News,
    Supply,
    Market,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CauseCertainty {
    Confirmed,
    Candidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RiskDisclosureKind {
    RightsOffering,
    CapitalReduction,
    Inquiry,
    TradingHalt,
    Administrative,
    MaterialCorrection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportanceReason {
    RiskDisclosure(RiskDisclosureKind),
    LargeContribution,
    LargeMoveAndWeight,
    UnconfirmedMove,
    ExRights,
    ConflictingReports,
    NotableContribution,
    Routine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmedCause {
    Present,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExRightsNotice {
    Present,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportConflict {
    Present,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BriefingRate(Ratio);

impl BriefingRate {
    #[must_use]
    pub const fn from_ratio(ratio: Ratio) -> Self {
        Self(ratio)
    }

    #[must_use]
    pub fn from_quotient(quotient: RatioQuotient) -> Self {
        match quotient {
            RatioQuotient::Exact(ratio) => Self(ratio),
            RatioQuotient::Approximate(ratio) => Self(Ratio::new(ratio.as_decimal())),
        }
    }

    #[must_use]
    pub const fn as_ratio(&self) -> Ratio {
        self.0
    }

    #[must_use]
    pub fn cmp_magnitude(&self, other: &Self) -> std::cmp::Ordering {
        self.0.as_decimal().abs().cmp(&other.0.as_decimal().abs())
    }

    fn reaches(self, threshold: Ratio) -> Reach {
        if self.0.as_decimal().abs() >= threshold.as_decimal() {
            Reach::Reached
        } else {
            Reach::Below
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    Reached,
    Below,
}

fn reaches(rate: Option<BriefingRate>, threshold: Ratio) -> Reach {
    rate.map_or(Reach::Below, |value| value.reaches(threshold))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportanceThresholds {
    pub warning_contribution: Ratio,
    pub warning_move: Ratio,
    pub warning_weight: Ratio,
    pub caution_move: Ratio,
    pub caution_contribution: Ratio,
}

impl ImportanceThresholds {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            warning_contribution: Ratio::new(Decimal::new(5, 3)),
            warning_move: Ratio::new(Decimal::new(70, 3)),
            warning_weight: Ratio::new(Decimal::new(50, 3)),
            caution_move: Ratio::new(Decimal::new(30, 3)),
            caution_contribution: Ratio::new(Decimal::new(2, 3)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportanceInput {
    pub risk_disclosure: Option<RiskDisclosureKind>,
    pub change: Option<BriefingRate>,
    pub contribution: Option<BriefingRate>,
    pub weight: Option<BriefingRate>,
    pub confirmed_cause: ConfirmedCause,
    pub ex_rights: ExRightsNotice,
    pub conflict: ReportConflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportanceVerdict {
    importance: BriefingImportance,
    reason: ImportanceReason,
}

impl ImportanceVerdict {
    #[must_use]
    pub const fn importance(self) -> BriefingImportance {
        self.importance
    }

    #[must_use]
    pub const fn reason(self) -> ImportanceReason {
        self.reason
    }
}

const fn verdict(importance: BriefingImportance, reason: ImportanceReason) -> ImportanceVerdict {
    ImportanceVerdict { importance, reason }
}

#[must_use]
pub fn judge_importance(
    input: &ImportanceInput,
    thresholds: &ImportanceThresholds,
) -> ImportanceVerdict {
    if let Some(kind) = input.risk_disclosure {
        return verdict(
            BriefingImportance::Warning,
            ImportanceReason::RiskDisclosure(kind),
        );
    }
    if reaches(input.contribution, thresholds.warning_contribution) == Reach::Reached {
        return verdict(
            BriefingImportance::Warning,
            ImportanceReason::LargeContribution,
        );
    }
    if reaches(input.change, thresholds.warning_move) == Reach::Reached
        && reaches(input.weight, thresholds.warning_weight) == Reach::Reached
    {
        return verdict(
            BriefingImportance::Warning,
            ImportanceReason::LargeMoveAndWeight,
        );
    }
    if reaches(input.change, thresholds.caution_move) == Reach::Reached
        && input.confirmed_cause == ConfirmedCause::Absent
    {
        return verdict(
            BriefingImportance::Caution,
            ImportanceReason::UnconfirmedMove,
        );
    }
    if input.ex_rights == ExRightsNotice::Present {
        return verdict(BriefingImportance::Caution, ImportanceReason::ExRights);
    }
    if input.conflict == ReportConflict::Present {
        return verdict(
            BriefingImportance::Caution,
            ImportanceReason::ConflictingReports,
        );
    }
    if reaches(input.contribution, thresholds.caution_contribution) == Reach::Reached {
        return verdict(
            BriefingImportance::Caution,
            ImportanceReason::NotableContribution,
        );
    }
    verdict(BriefingImportance::Reference, ImportanceReason::Routine)
}

#[must_use]
pub fn risk_disclosure_kind(title: &UntrustedText) -> Option<RiskDisclosureKind> {
    let text: String = title
        .as_untrusted_str()
        .chars()
        .filter(|letter| !letter.is_whitespace())
        .collect();
    let lifted = text.contains("해제");
    if text.contains("유상증자") || text.contains("유무상증자") {
        Some(RiskDisclosureKind::RightsOffering)
    } else if text.contains("감자") {
        Some(RiskDisclosureKind::CapitalReduction)
    } else if text.contains("조회공시") || text.contains("풍문또는보도") {
        Some(RiskDisclosureKind::Inquiry)
    } else if (text.contains("거래정지") || text.contains("매매정지")) && !lifted {
        Some(RiskDisclosureKind::TradingHalt)
    } else if text.contains("관리종목") && !lifted {
        Some(RiskDisclosureKind::Administrative)
    } else if text.contains("정정")
        && (text.contains("투자판단") || text.contains("주요사항보고서"))
    {
        Some(RiskDisclosureKind::MaterialCorrection)
    } else {
        None
    }
}

#[must_use]
pub fn ex_rights_notice(title: &UntrustedText) -> ExRightsNotice {
    let text = title.as_untrusted_str();
    if text.contains("배당락") || text.contains("권리락") {
        ExRightsNotice::Present
    } else {
        ExRightsNotice::Absent
    }
}

#[cfg(test)]
mod tests;
