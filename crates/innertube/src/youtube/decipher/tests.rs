use std::time::Instant;

use super::*;

const PLAYER: &str = include_str!("../../../tests/data/player.js");

async fn sign(runtime: &Runtime, n: &str, sig: Option<&str>) -> Result<Signed, DecipherError> {
    let sig = sig.map(str::to_owned);
    runtime.sign(Some(n.into()), Some("sig".into()), sig).await
}

#[test]
fn only_what_signing_needs_is_kept() {
    let Reduced { signature_timestamp, script } = reduce(PLAYER).unwrap();
    assert_eq!(signature_timestamp, 20001);
    for kept in ["rotate = ", "g.short.flip = ", "shared = {};", "pad = "] {
        assert!(script.contains(kept), "{kept} is missing from {script}");
    }
    for dropped in ["launch", "explode", "createElement", "unrelated", "timing"] {
        assert!(!script.contains(dropped), "{dropped} is in {script}");
    }
}

#[test]
fn a_script_of_another_shape_is_an_error() {
    let missing = |source: &str| match reduce(source) {
        Err(DecipherError::Shape(what)) => what,
        other => panic!("{other:?}"),
    };
    assert_eq!(missing("var a = 1;"), "wrapping function");
    assert_eq!(missing("(function(){})()"), "shared object");
    assert_eq!(missing("(function(g){var a=1;})({})"), "signing function");
    let untimed = PLAYER.replace("signatureTimestamp", "other");
    assert_eq!(missing(&untimed), "signature timestamp");
    assert!(matches!(reduce("(function(g){"), Err(DecipherError::Parse(_))));
}

#[tokio::test]
async fn values_are_passed_as_values() {
    let runtime = Runtime::start(reduce(PLAYER).unwrap().script).await.unwrap();
    let signed = sign(&runtime, "abc", Some("12345")).await.unwrap();
    assert_eq!(signed.n.as_deref(), Some("cba!"));
    assert_eq!(signed.sig.as_deref(), Some("45123"));
    // Would end a string, if it were pasted into one
    let signed = sign(&runtime, "\"); throw 1; (\"é", None).await.unwrap();
    assert_eq!(signed.n.as_deref(), Some("é\"( ;1 worht ;)\"!"));
    assert_eq!(signed.sig, None);
}

#[tokio::test]
async fn failures_and_endless_loops_end_and_the_next_call_works() {
    let runtime = Runtime::start(reduce(PLAYER).unwrap().script).await.unwrap();
    for n in ["broken", "stuck"] {
        let result = sign(&runtime, n, None).await;
        assert!(matches!(result, Err(DecipherError::Engine(_))), "{result:?}");
    }
    let signed = sign(&runtime, "abc", None).await.unwrap();
    assert_eq!(signed.n.as_deref(), Some("cba!"));

    let result = Runtime::start("(function(){ for(;;); })()".into()).await;
    assert!(matches!(result, Err(DecipherError::Engine(_))));
    let result = Runtime::start("(function a(){ a(); })()".into()).await;
    assert!(matches!(result, Err(DecipherError::Engine(_))));
}

#[tokio::test]
async fn an_address_is_signed_in_place() {
    let runtime = Runtime::start(reduce(PLAYER).unwrap().script).await.unwrap();
    let plain = Address::Url("https://a.test/v?n=abc&c=WEB_REMIX&x=a%2Cb");
    let url = decipher(&runtime, plain, "1.2").await.unwrap();
    assert_eq!(url.as_str(), "https://a.test/v?n=cba%21&c=WEB_REMIX&x=a%2Cb&cver=1.2");
    let cipher = Address::Cipher("s=12345&sp=sig&url=https://a.test/v%3Fn%3Dabc");
    let url = decipher(&runtime, cipher, "1.2").await.unwrap();
    assert_eq!(url.as_str(), "https://a.test/v?n=cba%21&sig=45123");
    let nothing = Address::Cipher("s=12345");
    let result = decipher(&runtime, nothing, "1.2").await;
    assert!(matches!(result, Err(DecipherError::Address)));
}

/// YouTube's own script can't be kept here. Results are those of YouTube.js for player e03ac44d.
#[tokio::test]
async fn the_real_script_signs_as_in_youtube_js() {
    let Some(path) = std::env::var_os("AVOCADO_PLAYER_JS") else {
        println!("skipped: AVOCADO_PLAYER_JS is not set to a copy of the player script e03ac44d");
        return;
    };
    let source = std::fs::read_to_string(path).unwrap();
    let start = Instant::now();
    let reduced = reduce(&source).unwrap();
    println!("reduced to {} bytes in {:?}", reduced.script.len(), start.elapsed());
    assert_eq!(reduced.signature_timestamp, 20802);
    let start = Instant::now();
    let runtime = Runtime::start(reduced.script).await.unwrap();
    println!("loaded in {:?}", start.elapsed());
    let start = Instant::now();
    let signed = sign(&runtime, "AbCdEfGh12345678", None).await.unwrap();
    println!("signed in {:?}", start.elapsed());
    assert_eq!(signed.n.as_deref(), Some("YFKuyZpnlCvgdQ"));
    let sig = "AOq0QJ8wRgIhAKx3bT9vYcWdEfGhIjKlMnOpQrStUvWxYz0123456789AiEA-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTU=";
    let signed = sign(&runtime, "zzTop_-9KqLmNoPQ", Some(sig)).await.unwrap();
    assert_eq!(signed.n.as_deref(), Some("A7qrzS-n6UbyVc"));
    assert_eq!(
        signed.sig.as_deref(),
        Some("=UTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkjihgfedcba-AEiA9876543210zYxWvUtSrQpOnMlKjIhGfEdWcYv9Tb3xKAhIgR08JAw")
    );
}
