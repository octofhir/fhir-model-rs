//! End-to-end request serialization and loopback HTTP. The responder returns
//! a fixed outcome without validating the synthetic Bundle.
use octofhir_fhir_model::{HttpServerProvider, ServerProvider};
use serde_json::{Value, json};
use std::time::Instant;

#[allow(dead_code)]
#[path = "../src/http_fixture.rs"]
mod http_fixture;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    const REQUESTS: usize = 3;
    const ENTRIES: usize = 15_000;
    let entry = json!({"resource":{
        "resourceType":"Patient","id":"example",
        "name":[{"family":"Example","given":["A","B"]}],
        "active":true,
        "identifier":[{"system":"urn:example","value":"12345"}]
    }});
    let mut bundle = json!({"resourceType":"Bundle","type":"collection"});
    bundle["entry"] = Value::Array(vec![entry; ENTRIES]);

    let base = http_fixture::serve(REQUESTS, |line, body| {
        assert!(line.starts_with("POST /Bundle/$validate"));
        assert!(body.contains("Parameters"));
        assert!(body.contains("Example"));
        (200, json!({"resourceType":"OperationOutcome"}))
    });
    let server = HttpServerProvider::new(base).unwrap();
    let start = Instant::now();
    for _ in 0..REQUESTS {
        let outcome = server
            .validate(&bundle, "create", &Value::Null)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(outcome["resourceType"], "OperationOutcome");
    }
    println!(
        "{REQUESTS} validation requests with {ENTRIES} entries each took {:?}",
        start.elapsed()
    );
}
