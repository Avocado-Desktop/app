//! Opaque strings handed to the client in `params` and `continuation`. YouTube uses base64 protobuf;
//! base64url JSON does the same job here. The client must send them back untouched, never read them.

use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::Value;

const BASE64URL: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new().with_encode_padding(false).with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

pub fn encode_token(value: &Value) -> String {
    BASE64URL.encode(value.to_string())
}

/// The object inside a token; `None` for anything this server didn't write.
pub fn decode_token(token: &str) -> Option<Value> {
    let json = BASE64URL.decode(token).ok()?;
    serde_json::from_slice(&json).ok().filter(Value::is_object)
}

/// A text field of a token that may be missing or junk.
pub fn token_field(token: Option<&str>, field: &str) -> Option<String> {
    match decode_token(token?)?.get_mut(field)?.take() {
        Value::String(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tokens_round_trip_and_reject_junk() {
        let token = json!({ "page": "home", "offset": 3 });
        assert_eq!(encode_token(&token), "eyJwYWdlIjoiaG9tZSIsIm9mZnNldCI6M30");
        assert_eq!(decode_token(&encode_token(&token)), Some(token));
        for junk in ["", "not json", "%%%", &encode_token(&json!([1])), &encode_token(&json!("text"))] {
            assert_eq!(decode_token(junk), None, "{junk}");
        }
    }
}
