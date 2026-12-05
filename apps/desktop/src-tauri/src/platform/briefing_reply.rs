use application::{
    BriefingReply, BriefingReplyReader, EvidenceNumber, MarketNote, ReplyCause, ReplyConflict,
    ReplyInstrument, ReplyRejection,
};
use domain::{BriefingCauseKind, CauseCertainty, Symbol, UntrustedText};
use serde::Deserialize;

pub const BRIEFING_REPLY_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"instruments":{"type":"array","items":{"type":"object","properties":{"symbol":{"type":"string"},"summary":{"type":"string"},"causes":{"type":"array","items":{"type":"object","properties":{"kind":{"type":"string","enum":["disclosure","inquiry","ex_dividend","news","supply","market"]},"text":{"type":"string"},"certainty":{"type":"string","enum":["confirmed","candidate"]},"evidence":{"type":"array","items":{"type":"integer"}}},"required":["kind","text","certainty","evidence"],"additionalProperties":false}},"conflicts":{"type":"array","items":{"type":"object","properties":{"first":{"type":"integer"},"second":{"type":"integer"}},"required":["first","second"],"additionalProperties":false}}},"required":["symbol","summary","causes","conflicts"],"additionalProperties":false}},"market":{"type":"array","items":{"type":"object","properties":{"text":{"type":"string"},"evidence":{"type":"array","items":{"type":"integer"}}},"required":["text","evidence"],"additionalProperties":false}}},"required":["instruments","market"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyDto {
    instruments: Vec<InstrumentDto>,
    #[serde(default)]
    market: Vec<NoteDto>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstrumentDto {
    symbol: String,
    summary: String,
    #[serde(default)]
    causes: Vec<CauseDto>,
    #[serde(default)]
    conflicts: Vec<ConflictDto>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CauseDto {
    kind: KindDto,
    text: String,
    certainty: CertaintyDto,
    evidence: Vec<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConflictDto {
    first: usize,
    second: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteDto {
    text: String,
    #[serde(default)]
    evidence: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KindDto {
    Disclosure,
    Inquiry,
    ExDividend,
    News,
    Supply,
    Market,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CertaintyDto {
    Confirmed,
    Candidate,
}

fn text(raw: &str) -> Result<UntrustedText, ReplyRejection> {
    UntrustedText::try_new(raw).map_err(|_error| ReplyRejection::Unreadable)
}

fn number(raw: usize) -> Result<EvidenceNumber, ReplyRejection> {
    EvidenceNumber::try_new(raw).map_err(|_error| ReplyRejection::Unreadable)
}

fn numbers(raw: &[usize]) -> Result<Vec<EvidenceNumber>, ReplyRejection> {
    raw.iter().copied().map(number).collect()
}

fn cause(dto: &CauseDto) -> Result<ReplyCause, ReplyRejection> {
    Ok(ReplyCause {
        kind: match dto.kind {
            KindDto::Disclosure => BriefingCauseKind::Disclosure,
            KindDto::Inquiry => BriefingCauseKind::Inquiry,
            KindDto::ExDividend => BriefingCauseKind::ExDividend,
            KindDto::News => BriefingCauseKind::News,
            KindDto::Supply => BriefingCauseKind::Supply,
            KindDto::Market => BriefingCauseKind::Market,
        },
        text: text(&dto.text)?,
        certainty: match dto.certainty {
            CertaintyDto::Confirmed => CauseCertainty::Confirmed,
            CertaintyDto::Candidate => CauseCertainty::Candidate,
        },
        evidence: numbers(&dto.evidence)?,
    })
}

fn instrument(dto: &InstrumentDto) -> Result<ReplyInstrument, ReplyRejection> {
    Ok(ReplyInstrument {
        symbol: Symbol::try_new(&dto.symbol).map_err(|_error| ReplyRejection::Unreadable)?,
        summary: text(&dto.summary)?,
        causes: dto.causes.iter().map(cause).collect::<Result<_, _>>()?,
        conflicts: dto
            .conflicts
            .iter()
            .map(|conflict| {
                Ok(ReplyConflict {
                    first: number(conflict.first)?,
                    second: number(conflict.second)?,
                })
            })
            .collect::<Result<_, ReplyRejection>>()?,
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct JsonBriefingReplyReader;

impl BriefingReplyReader for JsonBriefingReplyReader {
    fn read(&self, reply: &UntrustedText) -> Result<BriefingReply, ReplyRejection> {
        let raw = reply.as_untrusted_str();
        let body = raw
            .find('{')
            .zip(raw.rfind('}'))
            .and_then(|(start, end)| raw.get(start..=end))
            .ok_or(ReplyRejection::Unreadable)?;
        let dto: ReplyDto =
            serde_json::from_str(body).map_err(|_error| ReplyRejection::Unreadable)?;
        Ok(BriefingReply {
            instruments: dto
                .instruments
                .iter()
                .map(instrument)
                .collect::<Result<_, _>>()?,
            market: dto
                .market
                .iter()
                .map(|note| {
                    Ok(MarketNote {
                        text: text(&note.text)?,
                        evidence: numbers(&note.evidence)?,
                    })
                })
                .collect::<Result<_, ReplyRejection>>()?,
        })
    }
}

#[cfg(test)]
mod tests;
