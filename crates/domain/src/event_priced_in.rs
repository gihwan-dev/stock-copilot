use std::collections::BTreeSet;

use crate::UntrustedText;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimHashSignature(u64);

impl SimHashSignature {
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn as_u64(&self) -> &u64 {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsNoiseVerdict {
    Pass,
    DropLowSignalPattern,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedDisplayToken(String);

impl AllowedDisplayToken {
    #[must_use]
    pub fn new(value: &str) -> Self {
        Self(value.trim().to_owned())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostAuditVerdict {
    Passed,
    RejectedUnallowedNumber,
    RejectedAdvisoryCopy,
    RejectedEvasiveCopy,
    RejectedUxForbiddenWord,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NumericCore(String);

#[must_use]
pub fn classify_news_headline_noise(title: &UntrustedText) -> NewsNoiseVerdict {
    let raw = title.as_untrusted_str();
    let noisy_tags = [
        "[특징주]",
        "[로보뉴스]",
        "[AI시황]",
        "[포토]",
        "[부고]",
        "[인사]",
        "Why ",
        "Price Target Reiterated",
    ];
    if noisy_tags.iter().any(|tag| raw.contains(tag)) {
        NewsNoiseVerdict::DropLowSignalPattern
    } else {
        NewsNoiseVerdict::Pass
    }
}

#[must_use]
pub fn compute_simhash64(text: &UntrustedText) -> SimHashSignature {
    let mut weights = [0_i32; 64];
    for raw_token in text.as_untrusted_str().split_whitespace() {
        let cleaned: String = raw_token
            .chars()
            .filter(|ch| ch.is_alphanumeric())
            .collect();
        if cleaned.chars().count() < 2 {
            continue;
        }
        let mut hash: u64 = 14_695_981_039_346_656_037;
        for byte in cleaned.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(1_099_511_628_211);
        }
        for (bit_shift, slot) in (0_u32..64_u32).zip(weights.iter_mut()) {
            let mask = 1_u64.checked_shl(bit_shift).unwrap_or(0);
            if (hash & mask) != 0 {
                *slot = slot.saturating_add(1);
            } else {
                *slot = slot.saturating_sub(1);
            }
        }
    }
    let mut sig = 0_u64;
    for (bit_shift, tally) in (0_u32..64_u32).zip(weights.iter()) {
        if *tally > 0_i32 {
            sig |= 1_u64.checked_shl(bit_shift).unwrap_or(0);
        }
    }
    SimHashSignature::new(sig)
}

#[must_use]
pub const fn is_near_duplicate_simhash(
    left: SimHashSignature,
    right: SimHashSignature,
) -> NewsNoiseVerdict {
    if (left.0 ^ right.0).count_ones() <= 3 {
        NewsNoiseVerdict::DropLowSignalPattern
    } else {
        NewsNoiseVerdict::Pass
    }
}

fn extract_numeric_cores(source: &AllowedDisplayToken) -> Vec<NumericCore> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in source.as_str().chars() {
        if ch.is_ascii_digit() || (ch == '.' && !current.is_empty()) {
            current.push(ch);
        } else if ch != ',' && !current.is_empty() {
            out.push(NumericCore(current.trim_end_matches('.').to_owned()));
            current.clear();
        }
    }
    if !current.is_empty() {
        out.push(NumericCore(current.trim_end_matches('.').to_owned()));
    }
    out
}

fn without_citations(output: &UntrustedText) -> AllowedDisplayToken {
    let mut out = String::new();
    let mut chars = output.as_untrusted_str().chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '[' {
            out.push(ch);
            continue;
        }
        let mut digits = String::new();
        while let Some(digit) = chars.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }
        if !digits.is_empty() && chars.next_if_eq(&']').is_some() {
            out.push(' ');
        } else {
            out.push('[');
            out.push_str(&digits);
        }
    }
    AllowedDisplayToken::new(&out)
}

#[must_use]
pub fn audit_research_output(
    output: &UntrustedText,
    allowed_tokens: &[AllowedDisplayToken],
) -> PostAuditVerdict {
    let raw = output.as_untrusted_str();
    let ux_forbidden = [
        "보정",
        "MCP",
        "세션",
        "프로필",
        "격리",
        "큐",
        "사전 점검",
        "토큰",
    ];
    if ux_forbidden.iter().any(|word| raw.contains(word)) {
        return PostAuditVerdict::RejectedUxForbiddenWord;
    }
    let evasive = [
        "판단할 수 없",
        "판단 불가",
        "이전 값이 없어",
        "방향을 알 수 없",
    ];
    if evasive.iter().any(|phrase| raw.contains(phrase)) {
        return PostAuditVerdict::RejectedEvasiveCopy;
    }
    let advisory = [
        "지금 매수하세요",
        "즉시 매도하세요",
        "적극 매수",
        "강력 추천",
    ];
    if advisory.iter().any(|phrase| raw.contains(phrase)) {
        return PostAuditVerdict::RejectedAdvisoryCopy;
    }
    let mut allowed_numbers: BTreeSet<NumericCore> = BTreeSet::new();
    for small in [
        "1", "2", "3", "4", "5", "6", "7", "10", "14", "20", "30", "52", "60", "100",
    ] {
        allowed_numbers.insert(NumericCore(String::from(small)));
    }
    for token in allowed_tokens {
        for num in extract_numeric_cores(token) {
            allowed_numbers.insert(num);
        }
    }
    let candidate = without_citations(output);
    for found in extract_numeric_cores(&candidate) {
        if !allowed_numbers.contains(&found) {
            return PostAuditVerdict::RejectedUnallowedNumber;
        }
    }
    PostAuditVerdict::Passed
}

#[cfg(test)]
mod tests {
    use super::{
        AllowedDisplayToken, NewsNoiseVerdict, PostAuditVerdict, SimHashSignature,
        audit_research_output, classify_news_headline_noise, compute_simhash64,
        is_near_duplicate_simhash,
    };
    use crate::UntrustedText;

    fn text(value: &str) -> UntrustedText {
        UntrustedText::try_new(value).expect("문장")
    }

    #[test]
    fn post_auditor_catches_hallucinated_numbers_evasive_copy_and_ux6_words() {
        let pair = [
            AllowedDisplayToken::new("150.0억 원"),
            AllowedDisplayToken::new("+3.25%"),
            AllowedDisplayToken::new("1,250억"),
        ];
        assert_eq!(
            audit_research_output(
                &text("계약 규모는 150.0억 원이며 주가는 +3.25% 반응했어요 [1]."),
                &pair
            ),
            PostAuditVerdict::Passed
        );
        assert_eq!(
            audit_research_output(&text("매출 1,250억 원이에요 [2]"), &pair),
            PostAuditVerdict::Passed
        );
        assert_eq!(
            audit_research_output(&text("점수는 100"), &pair),
            PostAuditVerdict::Passed
        );
        assert_eq!(
            audit_research_output(&text("계약 규모는 980.5억 원에 달해요 [1]."), &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );
        let single = std::slice::from_ref(&pair[0]);
        assert_eq!(
            audit_research_output(
                &text("이전 값이 없어 방향을 판단할 수 없습니다 [1]."),
                single
            ),
            PostAuditVerdict::RejectedEvasiveCopy
        );
        assert_eq!(
            audit_research_output(&text("정규 세션 마감 후 보정된 수치예요 [1]."), single),
            PostAuditVerdict::RejectedUxForbiddenWord
        );
        assert_eq!(
            audit_research_output(&text("지금 매수하세요"), single),
            PostAuditVerdict::RejectedAdvisoryCopy
        );
    }

    #[test]
    fn citation_markers_are_not_audited_as_body_numbers() {
        let pair = [AllowedDisplayToken::new("+3.25%")];
        assert_eq!(
            audit_research_output(
                &text("주가는 +3.25% 반응했어요 [8].\n업종 흐름도 비슷해요 [12][16]."),
                &pair
            ),
            PostAuditVerdict::Passed
        );
        assert_eq!(
            audit_research_output(&text("업종은 8% 올랐어요 [12]."), &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );
        assert_eq!(
            audit_research_output(&text("업종은 [8.5] 수준이에요."), &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );
        assert_eq!(
            audit_research_output(&text("열린 괄호 [12 뒤 숫자예요."), &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );
        assert_eq!(
            audit_research_output(&text("빈 괄호 [] 다음 9예요."), &pair),
            PostAuditVerdict::RejectedUnallowedNumber
        );
    }

    #[test]
    fn noisy_headlines_and_near_duplicates_are_dropped() {
        assert_eq!(
            classify_news_headline_noise(&text("[특징주] 급등")),
            NewsNoiseVerdict::DropLowSignalPattern
        );
        assert_eq!(
            classify_news_headline_noise(&text("분기 실적 발표")),
            NewsNoiseVerdict::Pass
        );
        let first = compute_simhash64(&text("삼성전자 분기 영업이익 증가 발표 a"));
        let again = compute_simhash64(&text("삼성전자 분기 영업이익 증가 발표"));
        assert_eq!(
            is_near_duplicate_simhash(first, again),
            NewsNoiseVerdict::DropLowSignalPattern
        );
        assert_eq!(
            is_near_duplicate_simhash(SimHashSignature::new(0), SimHashSignature::new(u64::MAX)),
            NewsNoiseVerdict::Pass
        );
        assert_eq!(*compute_simhash64(&text("")).as_u64(), 0);
    }
}
