use super::classify_error_text;
use application::TurnFailure;

#[test]
fn numbers_that_are_not_stated_status_codes_are_not_classified() {
    for text in [
        "stream closed after 14012 ms",
        "used 1500 tokens",
        "1400 lines",
        "used 500 tokens",
        "error after 4010 ms",
        "status 5290",
    ] {
        assert_eq!(classify_error_text(text), None, "{text}");
    }
}

#[test]
fn stated_status_codes_are_classified() {
    let cases = [
        (
            "API Error: 401 {\"type\":\"error\"}",
            TurnFailure::Authentication,
        ),
        ("API Error: 429", TurnFailure::UsageLimit),
        ("status 529", TurnFailure::Overloaded),
        ("HTTP 503 Service Unavailable", TurnFailure::ServerError),
        (
            "request failed with status code 400",
            TurnFailure::InvalidRequest,
        ),
        ("Error: 402", TurnFailure::Billing),
    ];
    for (text, expected) in cases {
        assert_eq!(classify_error_text(text), Some(expected), "{text}");
    }
}

#[test]
fn known_phrases_are_classified_without_a_status_code() {
    let cases = [
        (
            "Invalid API key · Please run /login",
            TurnFailure::Authentication,
        ),
        ("Claude AI usage limit reached", TurnFailure::UsageLimit),
        ("Credit balance is too low", TurnFailure::Billing),
        ("Overloaded", TurnFailure::Overloaded),
        ("Internal server error", TurnFailure::ServerError),
        ("Prompt is too long", TurnFailure::InvalidRequest),
    ];
    for (text, expected) in cases {
        assert_eq!(classify_error_text(text), Some(expected), "{text}");
    }
}
