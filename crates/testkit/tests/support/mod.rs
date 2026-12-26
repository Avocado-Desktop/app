use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use avocado_testkit::Catalog;
use flate2::read::GzDecoder;
use serde_json::{Map, Value};

pub const ORIGIN: &str = "http://avocado.test";

/// The recordings of the TypeScript server, one JSON value per line.
#[allow(dead_code, reason = "not every test file replays recordings")]
pub fn golden(name: &str) -> impl Iterator<Item = Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.jsonl.gz"));
    BufReader::new(GzDecoder::new(File::open(path).unwrap())).lines().map(|line| serde_json::from_str(&line.unwrap()).unwrap())
}

pub fn respond(catalog: &Catalog, endpoint: &str, body: &Value) -> Option<Value> {
    let body: &Map<_, _> = body.as_object().unwrap();
    catalog.respond(endpoint, body, ORIGIN)
}
