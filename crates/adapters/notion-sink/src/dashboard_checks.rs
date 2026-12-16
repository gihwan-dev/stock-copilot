use serde_json::{Map, Value, json};

const HIDDEN: &str = "<가림>";
const HIDDEN_DIGITS: &str = "<숫자>";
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
        return Verdict::Absent;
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
            "actual": actual.cloned().unwrap_or(Value::Null),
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
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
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
        json!({
            "configuration": found.get("configuration"),
            "filter": found.get("filter"),
            "sorts": found.get("sorts"),
        })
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
    fn keys_the_response_lacks_are_not_drift_but_emptied_sections_are() {
        let checks = [
            Check::new("/configuration/chart_type", Expect::Exact("donut")),
            Check::new("/sorts", Expect::Filled),
        ];
        assert_eq!(judge(&json!({}), &checks).0, Drift::Settled);
        assert_eq!(
            judge(
                &json!({ "configuration": { "chart_type": "donut", "extra": 1_i32 } }),
                &checks
            )
            .0,
            Drift::Settled
        );
        assert_eq!(judge(&json!({ "sorts": [] }), &checks).0, Drift::Drifted);
        assert_eq!(
            judge(
                &json!({ "configuration": { "chart_type": "bar" } }),
                &checks
            )
            .0,
            Drift::Drifted
        );
    }

    #[test]
    fn notes_hide_notion_ids_and_long_digit_runs() {
        let view = json!({
            "configuration": { "type": "chart", "x_axis": { "property_id": "fk%5EY" } },
            "filter": { "property": "메모 98765437731", "page_id": "short" },
            "sorts": [{ "data_source_id": "0123456789abcdef0123456789abcdef" }],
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
        assert!(written.contains("메모 <숫자>"), "{written}");
        for hidden in ["98765437731", "0123456789abcdef", "01234567-89ab", "short"] {
            assert!(!written.contains(hidden), "{hidden}: {written}");
        }
    }
}
