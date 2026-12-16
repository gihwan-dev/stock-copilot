use serde_json::{Map, Value, json};

const HIDDEN: &str = "<가림>";
const HIDDEN_DIGITS: &str = "<숫자>";
const HIDDEN_TEXT: &str = "<글자>";
const SHOWN_TEXT_KEYS: [&str; 7] = [
    "type",
    "chart_type",
    "property_id",
    "property",
    "aggregator",
    "direction",
    "group_by",
];
const SHORTEST_HIDDEN_RUN: usize = 6;

#[derive(Debug, Clone)]
pub(crate) enum Expect {
    Exact(&'static str),
    Property { name: String, id: String },
    Filled,
}

#[derive(Debug, Clone)]
pub(crate) struct Check {
    path: &'static str,
    expect: Expect,
}

impl Check {
    pub(crate) const fn new(path: &'static str, expect: Expect) -> Self {
        Self { path, expect }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Same,
    Different,
    Absent,
}

impl Verdict {
    const fn word(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Different => "different",
            Self::Absent => "absent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drift {
    Settled,
    Drifted,
}

fn hex(byte: u8) -> Option<u8> {
    let digit = char::from(byte).to_digit(16)?;
    u8::try_from(digit).ok()
}

fn decoded(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut ahead = bytes.clone();
            let joined = ahead.next().and_then(hex).and_then(|high| {
                let low = ahead.next().and_then(hex)?;
                high.checked_mul(16)?.checked_add(low)
            });
            if let Some(found) = joined {
                out.push(found);
                bytes = ahead;
                continue;
            }
        }
        out.push(byte);
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn filled(found: &Value) -> Verdict {
    let empty = match found {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    };
    if empty {
        Verdict::Different
    } else {
        Verdict::Same
    }
}

fn verdict(actual: Option<&Value>, expect: &Expect) -> Verdict {
    let Some(found) = actual else {
        return match expect {
            Expect::Filled => Verdict::Different,
            Expect::Exact(_) | Expect::Property { .. } => Verdict::Absent,
        };
    };
    let text = match expect {
        Expect::Filled => return filled(found),
        Expect::Exact(_) | Expect::Property { .. } => found.as_str(),
    };
    let Some(word) = text else {
        return if found.is_null() {
            Verdict::Absent
        } else {
            Verdict::Different
        };
    };
    let same = match expect {
        Expect::Exact(wanted) => word == *wanted,
        Expect::Property { name, id } => word == name || decoded(word) == decoded(id),
        Expect::Filled => false,
    };
    if same {
        Verdict::Same
    } else {
        Verdict::Different
    }
}

fn shown(actual: Option<&Value>, expect: &Expect) -> Value {
    match (expect, actual) {
        (Expect::Filled, None) => json!("absent"),
        (Expect::Filled, Some(found)) => match filled(found) {
            Verdict::Same => json!("filled"),
            Verdict::Different | Verdict::Absent => json!("empty"),
        },
        (Expect::Exact(_) | Expect::Property { .. }, found) => {
            found.cloned().unwrap_or(Value::Null)
        }
    }
}

fn expected(expect: &Expect) -> Value {
    match expect {
        Expect::Exact(word) => json!(word),
        Expect::Property { name, id } => json!({ "name": name, "property_id": id }),
        Expect::Filled => json!("filled"),
    }
}

pub(crate) fn judge(view: &Value, checks: &[Check]) -> (Drift, Vec<Value>) {
    let mut drift = Drift::Settled;
    let mut notes = Vec::new();
    for check in checks {
        let actual = view.pointer(check.path);
        let found = verdict(actual, &check.expect);
        if found == Verdict::Different {
            drift = Drift::Drifted;
        }
        notes.push(json!({
            "path": check.path,
            "expected": expected(&check.expect),
            "actual": shown(actual, &check.expect),
            "verdict": found.word(),
        }));
    }
    (drift, notes)
}

fn notion_like(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|letter| *letter != '-').collect();
    letters.len() == 32 && letters.iter().all(char::is_ascii_hexdigit)
}

fn flush(out: &mut String, run: &mut String) {
    if run.chars().count() >= SHORTEST_HIDDEN_RUN {
        out.push_str(HIDDEN_DIGITS);
    } else {
        out.push_str(run);
    }
    run.clear();
}

fn masked_digits(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for letter in text.chars() {
        if letter.is_numeric() {
            run.push(letter);
        } else {
            flush(&mut out, &mut run);
            out.push(letter);
        }
    }
    flush(&mut out, &mut run);
    out
}

fn hidden_key(key: &str) -> bool {
    key == "id" || (key.ends_with("_id") && key != "property_id")
}

fn redacted(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, inner)| {
                    let shown = if hidden_key(key) {
                        json!(HIDDEN)
                    } else {
                        redacted(inner)
                    };
                    (key.clone(), shown)
                })
                .collect::<Map<String, Value>>(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(redacted).collect()),
        Value::String(text) if notion_like(text) => json!(HIDDEN),
        Value::String(text) => json!(masked_digits(text)),
        Value::Number(number) => json!(masked_digits(&number.to_string())),
        Value::Null | Value::Bool(_) => value.clone(),
    }
}

fn managed_text(value: &Value, key: &str) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(inner_key, inner)| (inner_key.clone(), managed_text(inner, inner_key)))
                .collect::<Map<String, Value>>(),
        ),
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| managed_text(item, key)).collect())
        }
        Value::String(_) if !SHOWN_TEXT_KEYS.contains(&key) => json!(HIDDEN_TEXT),
        Value::String(_) | Value::Number(_) | Value::Null | Value::Bool(_) => value.clone(),
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NoteHead<'note> {
    pub(crate) name: &'note str,
    pub(crate) kind: &'note str,
    pub(crate) result: &'note str,
}

pub(crate) fn note(head: NoteHead<'_>, checks: &[Value], view: Option<&Value>) -> String {
    let response = view.map(|found| {
        managed_text(
            &json!({
                "configuration": found.get("configuration"),
                "sorts": found.get("sorts"),
            }),
            "",
        )
    });
    redacted(&json!({
        "name": head.name,
        "kind": head.kind,
        "result": head.result,
        "checks": checks,
        "response": response,
    }))
    .to_string()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Check, Drift, Expect, NoteHead, decoded, judge, note};

    fn weight() -> Expect {
        Expect::Property {
            name: String::from("평가금액(원)"),
            id: String::from("fk%5EY"),
        }
    }

    #[test]
    fn property_ids_match_encoded_decoded_or_by_name() {
        assert_eq!(decoded("fk%5EY"), "fk^Y");
        assert_eq!(decoded("%EC%A2%85"), "종");
        assert_eq!(decoded("100%"), "100%");
        let checks = [Check::new("/configuration/y_axis/property_id", weight())];
        for shown in ["fk%5EY", "fk^Y", "평가금액(원)"] {
            let view = json!({ "configuration": { "y_axis": { "property_id": shown } } });
            assert_eq!(judge(&view, &checks).0, Drift::Settled, "{shown}");
        }
        let other = json!({ "configuration": { "y_axis": { "property_id": "abc" } } });
        assert_eq!(judge(&other, &checks).0, Drift::Drifted);
    }

    #[test]
    fn absent_axis_keys_are_not_drift_but_missing_or_emptied_sections_are() {
        let checks = [
            Check::new("/configuration/chart_type", Expect::Exact("donut")),
            Check::new("/sorts", Expect::Filled),
        ];
        let sorted = json!([{ "direction": "descending" }]);
        assert_eq!(
            judge(&json!({ "sorts": sorted }), &checks).0,
            Drift::Settled
        );
        assert_eq!(
            judge(
                &json!({ "configuration": { "chart_type": "donut", "extra": 1_i32 }, "sorts": sorted }),
                &checks
            )
            .0,
            Drift::Settled
        );
        for drifted in [
            json!({}),
            json!({ "sorts": null, "configuration": { "chart_type": "donut" } }),
            json!({ "sorts": [] }),
            json!({ "configuration": { "chart_type": "bar" }, "sorts": sorted }),
        ] {
            assert_eq!(judge(&drifted, &checks).0, Drift::Drifted, "{drifted}");
        }
    }

    #[test]
    fn notes_hide_notion_ids_and_long_digit_runs() {
        let view = json!({
            "configuration": {
                "type": "chart", "x_axis": { "property_id": "fk%5EY" },
                "label": "메모 98765437731", "limit": 98_765_437_731_u64, "page_id": "short",
            },
            "sorts": [{ "data_source_id": "0123456789abcdef0123456789abcdef", "property": "0123456789abcdef0123456789abcdef" }],
            "parent": { "database_id": "01234567-89ab-cdef-0123-456789abcdef" },
        });
        let checks = [Check::new("/configuration/x_axis/property_id", weight())];
        let head = NoteHead {
            name: "종목별 비중",
            kind: "chart",
            result: "same",
        };
        let written = note(head, &judge(&view, &checks).1, Some(&view));
        assert!(written.contains("fk%5EY"), "{written}");
        assert!(written.contains("\"label\":\"<글자>\""), "{written}");
        assert!(written.contains("\"limit\":\"<숫자>\""), "{written}");
        for hidden in [
            "98765437731",
            "0123456789abcdef",
            "01234567-89ab",
            "short",
            "메모",
        ] {
            assert!(!written.contains(hidden), "{hidden}: {written}");
        }
    }

    #[test]
    fn free_text_in_the_view_settings_is_hidden_whole() {
        let view = json!({
            "configuration": {
                "type": "chart", "chart_type": "donut", "caption": "계좌 987-65-437731",
                "y_axis": { "aggregator": "sum", "property_id": "fk%5EY" },
            },
            "sorts": [{ "property": "결제 처리 시각", "direction": "descending" }],
        });
        let head = NoteHead {
            name: "종목별 비중",
            kind: "chart",
            result: "same",
        };
        let written = note(head, &[], Some(&view));
        for hidden in ["987", "437731", "계좌"] {
            assert!(!written.contains(hidden), "{hidden}: {written}");
        }
        for shown in [
            "donut",
            "sum",
            "fk%5EY",
            "결제 처리 시각",
            "descending",
            "<글자>",
        ] {
            assert!(written.contains(shown), "{shown}: {written}");
        }
    }

    #[test]
    fn filter_values_never_reach_the_notes() {
        let view = json!({
            "filter": { "and": [
                { "property": "x", "number": { "equals": 98_765_437_731_u64 } },
                { "property": "y", "rich_text": { "contains": "987-65-437731" } },
            ] },
            "sorts": [{ "property": "결제 처리 시각", "direction": "descending" }],
        });
        let checks = [
            Check::new("/filter", Expect::Filled),
            Check::new("/sorts", Expect::Filled),
            Check::new("/missing", Expect::Filled),
        ];
        let (drift, notes) = judge(&view, &checks);
        assert_eq!(drift, Drift::Drifted);
        let head = NoteHead {
            name: "최근 거래",
            kind: "table",
            result: "patched",
        };
        let written = note(head, &notes, Some(&view));
        for hidden in [
            "98765437731",
            "987-65-437731",
            "437731",
            "987",
            "equals",
            "contains",
        ] {
            assert!(!written.contains(hidden), "{hidden}: {written}");
        }
        let actual: Vec<&serde_json::Value> = notes.iter().map(|found| &found["actual"]).collect();
        assert_eq!(
            actual,
            [&json!("filled"), &json!("filled"), &json!("absent")]
        );
        assert_eq!(notes[2]["verdict"], "different");
    }
}
