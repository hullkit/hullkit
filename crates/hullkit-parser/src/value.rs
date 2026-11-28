//! Typed values and the text formats each value type accepts.

use hullkit_manifest::ValueType;

/// A parsed flag or argument value. Mirrors the `value` variant of the `hullkit:plugin` contract.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A `boolean` flag.
    Boolean(bool),
    /// A `string`, `enum`, `path` or `url` value.
    Text(String),
    /// An `integer` value.
    Integer(i64),
    /// A finite `float` value.
    Float(f64),
    /// A `duration` value, in milliseconds.
    DurationMs(u64),
}

/// Parses `text` as a value of type `value_type`, checking `options` when there are any.
/// Returns what was expected on failure.
pub(crate) fn parse(
    value_type: ValueType,
    options: &[String],
    text: &str,
) -> Result<Value, String> {
    let value = match value_type {
        ValueType::Boolean => parse_bool(text).map(Value::Boolean),
        ValueType::String | ValueType::Enum => Some(Value::Text(text.to_owned())),
        ValueType::Integer => text.parse().ok().map(Value::Integer),
        ValueType::Float => text
            .parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Value::Float),
        ValueType::Path => {
            (!text.is_empty() && !text.contains('\0')).then(|| Value::Text(text.to_owned()))
        }
        ValueType::Url => is_url(text).then(|| Value::Text(text.to_owned())),
        ValueType::Duration => parse_duration(text).map(Value::DurationMs),
    };
    let value = value.ok_or_else(|| expected(value_type).to_owned())?;
    if !options.is_empty() && !options.iter().any(|option| option == text) {
        return Err(format!("one of: {}", options.join(", ")));
    }
    Ok(value)
}

/// Describes what `value_type` accepts, for error messages.
pub(crate) fn expected(value_type: ValueType) -> &'static str {
    match value_type {
        ValueType::Boolean => "true or false",
        ValueType::String | ValueType::Enum => "text",
        ValueType::Integer => "a whole number",
        ValueType::Float => "a number",
        ValueType::Path => "a non-empty path",
        ValueType::Url => "a URL such as https://example.com",
        ValueType::Duration => "a duration such as 500ms, 30s, 5m or 1h30m",
    }
}

/// Booleans from environment variables: `1`, `true`, `yes`, `on` and `0`, `false`, `no`, `off`,
/// in any case.
fn parse_bool(text: &str) -> Option<bool> {
    const TRUE: [&str; 4] = ["1", "true", "yes", "on"];
    const FALSE: [&str; 4] = ["0", "false", "no", "off"];
    if TRUE.iter().any(|t| t.eq_ignore_ascii_case(text)) {
        Some(true)
    } else if FALSE.iter().any(|f| f.eq_ignore_ascii_case(text)) {
        Some(false)
    } else {
        None
    }
}

/// `scheme://rest`, where the scheme is a letter followed by letters, digits, `+`, `-` or `.`,
/// and the rest is non-empty with no whitespace.
fn is_url(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !rest.is_empty()
        && !rest.chars().any(char::is_whitespace)
}

/// One or more `<digits><unit>` parts with units `ms`, `s`, `m`, `h` and `d`, such as `1h30m`.
/// Returns `None` on bad syntax or overflow.
pub(crate) fn parse_duration(text: &str) -> Option<u64> {
    let mut rest = text;
    let mut total: u64 = 0;
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if digits == 0 {
            return None;
        }
        let number: u64 = rest.get(..digits)?.parse().ok()?;
        rest = rest.get(digits..)?;
        let (unit_ms, unit_len) = if rest.starts_with("ms") {
            (1, 2)
        } else {
            let unit = match rest.chars().next()? {
                's' => 1_000,
                'm' => 60_000,
                'h' => 3_600_000,
                'd' => 86_400_000,
                _ => return None,
            };
            (unit, 1)
        };
        rest = rest.get(unit_len..)?;
        total = total.checked_add(number.checked_mul(unit_ms)?)?;
    }
    Some(total)
}

/// Converts a manifest default to values. Returns `None` if it does not match the type, which
/// manifest validation rules out.
pub(crate) fn from_default(value_type: ValueType, json: &serde_json::Value) -> Option<Vec<Value>> {
    match json {
        serde_json::Value::Array(items) => items
            .iter()
            .map(|item| one_default(value_type, item))
            .collect(),
        single => one_default(value_type, single).map(|value| vec![value]),
    }
}

fn one_default(value_type: ValueType, json: &serde_json::Value) -> Option<Value> {
    match value_type {
        ValueType::Boolean => json.as_bool().map(Value::Boolean),
        ValueType::String | ValueType::Enum | ValueType::Path | ValueType::Url => {
            json.as_str().map(|s| Value::Text(s.to_owned()))
        }
        ValueType::Integer => json.as_i64().map(Value::Integer),
        ValueType::Float => json.as_f64().map(Value::Float),
        ValueType::Duration => json.as_u64().map(Value::DurationMs),
    }
}
