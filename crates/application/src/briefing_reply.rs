use domain::{BriefingCauseKind, CauseCertainty, Symbol, UntrustedText};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvidenceNumber(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceNumberError {
    Zero,
}

impl EvidenceNumber {
    pub const fn try_new(value: usize) -> Result<Self, EvidenceNumberError> {
        if value == 0 {
            return Err(EvidenceNumberError::Zero);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn as_usize(&self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvidenceCount(usize);

impl EvidenceCount {
    #[must_use]
    pub const fn new(value: usize) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_usize(&self) -> usize {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyCause {
    pub kind: BriefingCauseKind,
    pub text: UntrustedText,
    pub certainty: CauseCertainty,
    pub evidence: Vec<EvidenceNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyConflict {
    pub first: EvidenceNumber,
    pub second: EvidenceNumber,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyInstrument {
    pub symbol: Symbol,
    pub summary: UntrustedText,
    pub causes: Vec<ReplyCause>,
    pub conflicts: Vec<ReplyConflict>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketNote {
    pub text: UntrustedText,
    pub evidence: Vec<EvidenceNumber>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BriefingReply {
    pub instruments: Vec<ReplyInstrument>,
    pub market: Vec<MarketNote>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyRejection {
    Unreadable,
    UnknownInstrument,
    DuplicateInstrument,
    SummaryTooLong,
    EmptyText,
    MissingEvidence,
    UnknownEvidence,
    ForeignEvidence,
    SelfConflict,
}

pub trait BriefingReplyReader: Send + Sync {
    fn read(&self, reply: &UntrustedText) -> Result<BriefingReply, ReplyRejection>;
}

fn known(numbers: &[EvidenceNumber], owners: &[Option<Symbol>]) -> Result<(), ReplyRejection> {
    if numbers
        .iter()
        .all(|number| number.as_usize() <= owners.len())
    {
        Ok(())
    } else {
        Err(ReplyRejection::UnknownEvidence)
    }
}

fn own(
    numbers: &[EvidenceNumber],
    owners: &[Option<Symbol>],
    symbol: &Symbol,
) -> Result<(), ReplyRejection> {
    known(numbers, owners)?;
    let foreign = numbers.iter().any(|number| {
        number
            .as_usize()
            .checked_sub(1)
            .and_then(|index| owners.get(index))
            .and_then(Option::as_ref)
            .is_some_and(|owner| owner != symbol)
    });
    if foreign {
        Err(ReplyRejection::ForeignEvidence)
    } else {
        Ok(())
    }
}

fn written(text: &UntrustedText) -> Result<(), ReplyRejection> {
    if text.as_untrusted_str().trim().is_empty() {
        Err(ReplyRejection::EmptyText)
    } else {
        Ok(())
    }
}

fn cited(numbers: &[EvidenceNumber]) -> Result<(), ReplyRejection> {
    if numbers.is_empty() {
        Err(ReplyRejection::MissingEvidence)
    } else {
        Ok(())
    }
}

fn check_instrument(
    item: &ReplyInstrument,
    owners: &[Option<Symbol>],
) -> Result<(), ReplyRejection> {
    if item.summary.as_untrusted_str().chars().count() > 40 {
        return Err(ReplyRejection::SummaryTooLong);
    }
    written(&item.summary)?;
    for cause in &item.causes {
        written(&cause.text)?;
        cited(&cause.evidence)?;
        own(&cause.evidence, owners, &item.symbol)?;
    }
    for conflict in &item.conflicts {
        if conflict.first == conflict.second {
            return Err(ReplyRejection::SelfConflict);
        }
        own(
            &[conflict.first.clone(), conflict.second.clone()],
            owners,
            &item.symbol,
        )?;
    }
    Ok(())
}

pub fn check_reply(
    reply: &BriefingReply,
    held: &[Symbol],
    owners: &[Option<Symbol>],
) -> Result<(), ReplyRejection> {
    let mut seen = BTreeSet::new();
    for item in &reply.instruments {
        if !held.contains(&item.symbol) {
            return Err(ReplyRejection::UnknownInstrument);
        }
        if !seen.insert(&item.symbol) {
            return Err(ReplyRejection::DuplicateInstrument);
        }
        check_instrument(item, owners)?;
    }
    for note in &reply.market {
        written(&note.text)?;
        cited(&note.evidence)?;
        known(&note.evidence, owners)?;
    }
    Ok(())
}
