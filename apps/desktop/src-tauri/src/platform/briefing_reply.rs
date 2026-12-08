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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FenceKind {
    Json,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FenceState {
    Outside,
    Inside(FenceKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuoteState {
    Outside,
    Inside,
    Escaped,
}

fn try_parse(raw: &str) -> Option<ReplyDto> {
    serde_json::from_str(raw.trim()).ok()
}

fn outer_object(raw: &str) -> Option<&str> {
    let (start, end) = raw.find('{').zip(raw.rfind('}'))?;
    raw.get(start..=end)
}

fn parse_fence_block(kind: FenceKind, block: &str) -> Option<ReplyDto> {
    match kind {
        FenceKind::Json => try_parse(block).or_else(|| outer_object(block).and_then(try_parse)),
        FenceKind::Other => None,
    }
}

fn parse_fenced_and_outside(raw: &str) -> (Option<ReplyDto>, String) {
    let mut state = FenceState::Outside;
    let mut block = String::new();
    let mut outside = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        match (state, trimmed.strip_prefix("```")) {
            (FenceState::Outside, Some(info)) => {
                let tag = info.trim();
                let kind = if tag.is_empty() || tag.eq_ignore_ascii_case("json") {
                    FenceKind::Json
                } else {
                    FenceKind::Other
                };
                block.clear();
                state = FenceState::Inside(kind);
            }
            (FenceState::Inside(kind), Some(info)) if info.trim().is_empty() => {
                if let Some(dto) = parse_fence_block(kind, &block) {
                    return (Some(dto), outside);
                }
                block.clear();
                state = FenceState::Outside;
            }
            (FenceState::Inside(_), Some(_) | None) => {
                block.push_str(line);
                block.push('\n');
            }
            (FenceState::Outside, None) => {
                outside.push_str(line);
                outside.push('\n');
            }
        }
    }
    let trailing = match state {
        FenceState::Inside(kind) => parse_fence_block(kind, &block),
        FenceState::Outside => None,
    };
    (trailing, outside)
}

const fn next_quote_state(state: QuoteState, ch: char) -> QuoteState {
    match (state, ch) {
        (QuoteState::Outside, '"') => QuoteState::Inside,
        (QuoteState::Outside, _) | (QuoteState::Inside, '"') => QuoteState::Outside,
        (QuoteState::Inside, '\\') => QuoteState::Escaped,
        (QuoteState::Inside | QuoteState::Escaped, _) => QuoteState::Inside,
    }
}

fn parse_top_level_objects(raw: &str) -> Option<ReplyDto> {
    let mut quote = QuoteState::Outside;
    let mut depth = 0_usize;
    let mut start = None;
    for (index, ch) in raw.char_indices() {
        if depth == 0_usize {
            if ch == '{' {
                start = Some(index);
                depth = 1_usize;
                quote = QuoteState::Outside;
            }
            continue;
        }
        quote = next_quote_state(quote, ch);
        match (quote, ch) {
            (QuoteState::Outside, '{') => depth = depth.saturating_add(1_usize),
            (QuoteState::Outside, '}') => {
                depth = depth.saturating_sub(1_usize);
                if depth == 0_usize
                    && let Some(begin) = start.take()
                    && let Some(dto) = raw.get(begin..=index).and_then(try_parse)
                {
                    return Some(dto);
                }
            }
            (QuoteState::Outside | QuoteState::Inside | QuoteState::Escaped, _) => {}
        }
    }
    None
}

fn parse_dto(raw: &str) -> Result<ReplyDto, ReplyRejection> {
    if let Some(dto) = try_parse(raw) {
        return Ok(dto);
    }
    let (fenced, outside) = parse_fenced_and_outside(raw);
    fenced
        .or_else(|| outer_object(&outside).and_then(try_parse))
        .or_else(|| parse_top_level_objects(&outside))
        .ok_or(ReplyRejection::Unreadable)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct JsonBriefingReplyReader;

impl BriefingReplyReader for JsonBriefingReplyReader {
    fn read(&self, reply: &UntrustedText) -> Result<BriefingReply, ReplyRejection> {
        let dto = parse_dto(reply.as_untrusted_str())?;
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
