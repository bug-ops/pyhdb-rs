//! Refusal of requests whose JSON numbers would change while being parsed.
//!
//! The protocol layer parses numbers into `i64`, `u64` or `f64`, so the loss is only visible in
//! the raw text, which both transports hand to [`inspect`] first.

use rmcp::model::{ErrorData, RequestId, ServerJsonRpcMessage};
use serde::de::IgnoredAny;
use serde_json::Number;

/// Cap on the member path quoted in an error message.
const MAX_PATH_BYTES: usize = 256;

/// `serde_json`'s recursion limit: the protocol layer cannot parse anything deeper.
const MAX_DEPTH: usize = 128;

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The error reply for `message`, or `None` if it may be passed on to the protocol layer.
pub(super) fn inspect(message: &[u8]) -> Option<ServerJsonRpcMessage> {
    // The same preprocessing as rmcp applies, or a byte order mark would slip past the scan.
    let message = message.strip_suffix(b"\r").unwrap_or(message);
    let message = message.strip_prefix(UTF8_BOM).unwrap_or(message);
    match scan(message, is_exact) {
        Ok(Scan {
            inexact: Some(path),
            id: Some(id),
            is_call: true,
        }) => {
            let text = format!(
                "The number at {path} cannot be represented exactly; send it as a JSON string"
            );
            Some(ServerJsonRpcMessage::error(
                ErrorData::invalid_params(text, None),
                serde_json::from_slice::<RequestId>(id).ok(),
            ))
        }
        Ok(_) => None,
        // Whatever the protocol layer can read but this scan cannot is refused, not trusted.
        Err(Malformed) => serde_json::from_slice::<IgnoredAny>(message)
            .is_ok()
            .then(|| {
                ServerJsonRpcMessage::error(
                    ErrorData::invalid_request("Invalid request", None),
                    None,
                )
            }),
    }
}

/// A decimal number in normal form: no leading or trailing zero digits, zero has no sign.
#[derive(Debug, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    digits: Vec<u8>,
    exponent: i64,
}

impl Decimal {
    /// The value of a JSON number token; `None` if its exponent does not fit in `i64`.
    pub fn parse(token: &str) -> Option<Self> {
        let (negative, token) = token
            .strip_prefix('-')
            .map_or((false, token), |rest| (true, rest));
        let (mantissa, exponent) = token.split_once(['e', 'E']).unwrap_or((token, "0"));
        let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let mut digits: Vec<u8> = integer
            .bytes()
            .chain(fraction.bytes())
            .skip_while(|&digit| digit == b'0')
            .collect();
        let trailing = digits.iter().rev().take_while(|&&d| d == b'0').count();
        digits.truncate(digits.len() - trailing);
        if digits.is_empty() {
            return Some(Self {
                negative: false,
                digits,
                exponent: 0,
            });
        }
        let exponent = exponent
            .parse::<i64>()
            .ok()?
            .checked_sub(i64::try_from(fraction.len()).ok()?)?
            .checked_add(i64::try_from(trailing).ok()?)?;
        Some(Self {
            negative,
            digits,
            exponent,
        })
    }
}

/// Whether parsing `token` keeps its decimal value; `None` if it is not a JSON number.
pub fn is_exact(token: &str) -> Option<bool> {
    let Ok(number) = serde_json::from_str::<Number>(token) else {
        // A well-formed number that is out of range still skips without an error.
        return serde_json::from_str::<IgnoredAny>(token)
            .ok()
            .map(|_| false);
    };
    Some(
        Decimal::parse(token).is_some_and(|sent| Decimal::parse(&number.to_string()) == Some(sent)),
    )
}

/// The scan cannot vouch for a message: not JSON, or nested deeper than [`MAX_DEPTH`].
#[derive(Debug)]
pub struct Malformed;

/// What [`scan`] learned about a message.
#[derive(Debug, Default)]
pub struct Scan<'a> {
    /// Path of the first number that parsing would change.
    pub inexact: Option<String>,
    /// Raw text of the top-level `id` member; empty for an object or array.
    id: Option<&'a [u8]>,
    /// Whether there is a top-level `method` member.
    is_call: bool,
}

/// An open object or array and the member being read.
enum Frame<'a> {
    Object(&'a [u8]),
    Array(usize),
}

struct Cursor<'a> {
    text: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&mut self) -> Option<u8> {
        while matches!(
            self.text.get(self.position),
            Some(b' ' | b'\t' | b'\n' | b'\r')
        ) {
            self.position += 1;
        }
        self.text.get(self.position).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.position += usize::from(found);
        found
    }

    /// A string including its quotes.
    fn string(&mut self) -> Result<&'a [u8], Malformed> {
        if self.peek() != Some(b'"') {
            return Err(Malformed);
        }
        let start = self.position;
        self.position += 1;
        loop {
            match self.text.get(self.position).ok_or(Malformed)? {
                b'"' => break,
                b'\\' => self.position += 2,
                _ => self.position += 1,
            }
        }
        self.position += 1;
        Ok(&self.text[start..self.position])
    }

    /// An object key and the colon after it.
    fn key(&mut self) -> Result<&'a [u8], Malformed> {
        let key = self.string()?;
        if self.eat(b':') {
            Ok(key)
        } else {
            Err(Malformed)
        }
    }

    /// A number or literal.
    fn word(&mut self) -> &'a [u8] {
        let start = self.position;
        while self
            .text
            .get(self.position)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'+' | b'.'))
        {
            self.position += 1;
        }
        &self.text[start..self.position]
    }
}

/// Walk `text` without recursion, passing every number token to `exact`.
pub fn scan(
    text: &[u8],
    mut exact: impl FnMut(&str) -> Option<bool>,
) -> Result<Scan<'_>, Malformed> {
    let mut cursor = Cursor { text, position: 0 };
    let mut stack = Vec::new();
    let mut found = Scan::default();
    loop {
        let first = cursor.peek().ok_or(Malformed)?;
        let top_level = match stack.as_slice() {
            [Frame::Object(key)] => serde_json::from_slice::<String>(key).ok(),
            _ => None,
        };
        if matches!(first, b'{' | b'[') && stack.len() == MAX_DEPTH {
            return Err(Malformed);
        }
        let value: &[u8] = match first {
            b'{' => {
                cursor.position += 1;
                if !cursor.eat(b'}') {
                    stack.push(Frame::Object(cursor.key()?));
                    record(&mut found, top_level.as_deref(), b"");
                    continue;
                }
                b""
            }
            b'[' => {
                cursor.position += 1;
                if !cursor.eat(b']') {
                    stack.push(Frame::Array(0));
                    record(&mut found, top_level.as_deref(), b"");
                    continue;
                }
                b""
            }
            b'"' => cursor.string()?,
            _ => {
                let word = cursor.word();
                if !matches!(word, b"true" | b"false" | b"null") {
                    let token = std::str::from_utf8(word).map_err(|_| Malformed)?;
                    if !exact(token).ok_or(Malformed)? && found.inexact.is_none() {
                        found.inexact = Some(path(&stack));
                    }
                }
                word
            }
        };
        record(&mut found, top_level.as_deref(), value);
        loop {
            let Some(frame) = stack.last_mut() else {
                return match cursor.peek() {
                    None => Ok(found),
                    Some(_) => Err(Malformed),
                };
            };
            if cursor.eat(b',') {
                match frame {
                    Frame::Object(key) => *key = cursor.key()?,
                    Frame::Array(index) => *index += 1,
                }
                break;
            }
            let close = match frame {
                Frame::Object(_) => b'}',
                Frame::Array(_) => b']',
            };
            if !cursor.eat(close) {
                return Err(Malformed);
            }
            stack.pop();
        }
    }
}

fn record<'a>(found: &mut Scan<'a>, key: Option<&str>, value: &'a [u8]) {
    match key {
        Some("id") => found.id = Some(value),
        Some("method") => found.is_call = true,
        _ => {}
    }
}

fn path(stack: &[Frame<'_>]) -> String {
    let mut path = String::new();
    for frame in stack {
        match frame {
            Frame::Object(key) => {
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(&serde_json::from_slice::<String>(key).unwrap_or_default());
            }
            Frame::Array(index) => {
                path.push('[');
                path.push_str(&index.to_string());
                path.push(']');
            }
        }
        if path.len() > MAX_PATH_BYTES {
            path.truncate(path.floor_char_boundary(MAX_PATH_BYTES));
            break;
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rmcp::model::{ErrorCode, JsonRpcError};

    use super::*;

    fn request(value: &str) -> String {
        format!(r#"{{"jsonrpc":"2.0","method":"tools/call","params":{{"a":{value}}},"id":7}}"#)
    }

    fn refusal(message: &[u8]) -> Option<JsonRpcError> {
        inspect(message).map(|reply| match reply {
            ServerJsonRpcMessage::Error(error) => error,
            other => panic!("not an error: {other:?}"),
        })
    }

    #[test]
    fn numbers_that_would_change_are_refused() {
        for value in [
            "7777777777777777777777777777777777",
            "5192296858534827628530496329220096",
            "0.12345678901234567890123",
            "100000000000000000001",
            "1.00000000000000000001",
            "18446744073709551617",
            "-9223372036854775809",
            "1.5e-400",
            "1e309",
            "-1e309",
            "1e99999999999999999999",
            "[1,[2,1e309]]",
        ] {
            let error = refusal(request(value).as_bytes()).unwrap_or_else(|| panic!("{value}"));
            assert_eq!(error.error.code, ErrorCode::INVALID_PARAMS, "{value}");
            assert_eq!(error.id, Some(RequestId::Number(7)), "{value}");
            assert!(!error.error.message.contains(value), "{value}");
        }
    }

    #[test]
    fn exact_numbers_and_number_like_strings_pass() {
        for value in [
            "12.34",
            "1.10",
            "0.1",
            "-0",
            "0e99999999999999999999",
            "1E2",
            "100000000000000000000.0",
            "9007199254740992",
            "18446744073709551615",
            "-9223372036854775808",
            "1.7976931348623157e308",
            r#""1e309""#,
            r#""\"1e309""#,
            r#"[true,false,null,{},[],"\\"]"#,
        ] {
            assert!(refusal(request(value).as_bytes()).is_none(), "{value}");
        }
    }

    #[test]
    fn the_path_names_the_member() {
        let message = br#"{"id":"x","method":"m","params":{"ab":[0,{"c":1e309}]}}"#;
        let error = refusal(message).unwrap();
        assert_eq!(error.id, Some(RequestId::String("x".into())));
        assert!(error.error.message.contains("params.ab[1].c"), "{error:?}");
    }

    #[test]
    fn long_paths_are_cut_at_a_character_boundary() {
        let key = "é".repeat(MAX_PATH_BYTES);
        let message = format!(r#"{{"id":1,"method":"m","{key}":1e309}}"#);
        let error = refusal(message.as_bytes()).unwrap();
        assert!(error.error.message.len() < 2 * MAX_PATH_BYTES);
    }

    #[test]
    fn byte_order_mark_carriage_return_and_duplicate_keys_do_not_hide_a_number() {
        let marked = format!("\u{feff}{}\r", request("1e309"));
        assert!(refusal(marked.as_bytes()).is_some());
        let twice = br#"{"id":1,"method":"m","a":1e309,"a":1}"#;
        assert!(refusal(twice).is_some());
    }

    #[test]
    fn notifications_and_responses_pass() {
        for message in [
            r#"{"method":"notifications/progress","params":{"progress":1e309}}"#,
            r#"{"id":1,"result":{"n":1e309}}"#,
            r#"[{"id":1,"method":"m","n":1e309}]"#,
            r#"{"params":{"id":1,"method":"m","n":1e309}}"#,
        ] {
            assert!(refusal(message.as_bytes()).is_none(), "{message}");
        }
    }

    #[test]
    fn an_id_that_cannot_be_read_is_left_out() {
        for id in ["1e309", "18446744073709551617", "{}", "[1]", "1.5"] {
            let message = format!(r#"{{"id":{id},"method":"m","n":1e309}}"#);
            assert_eq!(refusal(message.as_bytes()).unwrap().id, None, "{id}");
        }
    }

    /// A request whose number sits inside `depth` containers.
    fn nested(depth: usize) -> String {
        let arrays = depth - 2;
        request(&format!(
            "{}1e309{}",
            "[".repeat(arrays),
            "]".repeat(arrays)
        ))
    }

    #[test]
    fn nesting_up_to_the_limit_is_scanned() {
        let error = refusal(nested(MAX_DEPTH).as_bytes()).unwrap();
        assert_eq!(error.error.code, ErrorCode::INVALID_PARAMS);
        assert_eq!(error.id, Some(RequestId::Number(7)));
    }

    #[test]
    fn deeper_nesting_is_refused_without_being_scanned() {
        for depth in [MAX_DEPTH + 1, 100_000] {
            let error = refusal(nested(depth).as_bytes()).unwrap();
            assert_eq!(error.error.code, ErrorCode::INVALID_REQUEST, "{depth}");
            assert_eq!(error.id, None, "{depth}");
        }
        assert!(refusal("[".repeat(100_000).as_bytes()).is_none());
    }

    #[test]
    fn the_protocol_layer_cannot_parse_past_the_limit() {
        let deep = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(serde_json::from_str::<serde_json::Value>(&deep).is_err());
    }

    #[test]
    fn malformed_input_is_left_to_the_protocol_layer() {
        for message in ["", "{", "01", "{\"a\" 1}", "[1,]", "{} x", "\"open", "nul"] {
            assert!(refusal(message.as_bytes()).is_none(), "{message}");
        }
    }

    proptest! {
        #[test]
        fn shortest_float_forms_pass(value in prop::num::f64::NORMAL | prop::num::f64::ZERO) {
            let text = serde_json::to_string(&value).unwrap();
            prop_assert_eq!(is_exact(&text), Some(true));
        }

        #[test]
        fn integers_pass(signed in any::<i64>(), unsigned in any::<u64>()) {
            prop_assert_eq!(is_exact(&signed.to_string()), Some(true));
            prop_assert_eq!(is_exact(&unsigned.to_string()), Some(true));
        }

        #[test]
        fn more_digits_than_a_float_holds_are_refused(text in "[1-9]\\.[0-9]{18,30}[1-9]") {
            prop_assert_eq!(is_exact(&text), Some(false));
        }
    }
}
