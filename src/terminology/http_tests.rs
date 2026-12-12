use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

use serde_json::{Value, json};

use super::*;

/// A one-request-per-connection HTTP server answering by request line.
fn serve(count: usize, answer: impl FnMut(&str, &str) -> (u16, Value) + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        let mut answer = answer;
        for stream in listener.incoming().take(count) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut length = 0;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (status, reply) = answer(&request_line, &String::from_utf8(body).unwrap());
            let reply = reply.to_string();
            write!(
                stream,
                "HTTP/1.1 {status} X\r\ncontent-type: application/fhir+json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
    format!("http://{address}")
}

fn request_url(line: &str) -> reqwest::Url {
    let target = line.split_whitespace().nth(1).unwrap();
    reqwest::Url::parse(&format!("http://localhost{target}")).unwrap()
}

fn answer(request: &str, body: &str) -> (u16, Value) {
    let expansion = json!({"resourceType": "ValueSet", "expansion": {
        "total": 2, "parameter": [{"name": "used-codesystem", "valueUri": "http://s|1"}],
        "contains": [{"system": "http://s", "code": "a", "contains": [{"system": "http://s", "code": "b"}]}]}});
    if request.starts_with("POST") {
        assert!(body.contains("\"valueSet\""));
        return (200, expansion);
    }
    if request.contains("url=http%3A%2F%2Fx%2Fknown") {
        assert!(request.contains("valueSetVersion=2") && request.contains("count=100"));
        return (200, expansion);
    }
    if request.contains("url=http%3A%2F%2Fx%2Fbroken") {
        return (
            500,
            json!({"resourceType": "OperationOutcome", "issue": [
            {"severity": "error", "code": "exception", "details": {"text": "boom"}}]}),
        );
    }
    (
        422,
        json!({"resourceType": "OperationOutcome", "issue": [
        {"severity": "error", "code": "not-found", "diagnostics": "ValueSet not found"}]}),
    )
}

#[tokio::test]
async fn translate_uses_the_servers_codings_and_encoded_query() {
    let provider = HttpTerminologyProvider::new(serve(1, |line, _| {
        let endpoint = request_url(line);
        assert_eq!(endpoint.path(), "/ConceptMap/$translate");
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        assert_eq!(query.len(), 4);
        assert_eq!(query["code"], "A&B + #1");
        assert_eq!(query["system"], "http://x/source?code=a+b");
        assert_eq!(query["url"], "http://x/map?one=1&two=2");
        assert_eq!(query["conceptMapVersion"], "1+2");
        (200, json!({"resourceType":"Parameters","parameter":[
            {"name":"match","part":[
                {"name":"concept","valueCoding":{"system":"http://target","code":"H","display":"House"}},
                {"name":"equivalence","valueCode":"equivalent"}]},
            {"name":"match","part":[{"name":"equivalence","valueCode":"unmatched"}]},
            {"name":"match","part":[
                {"name":"equivalence","valueCode":"wider"},
                {"name":"concept","valueCoding":{"code":"X","system":"http://other"}}]},
            {"name":"message","valueString":"Two mappings"},
            {"name":"result","valueBoolean":true}
        ]}))
    })).unwrap();
    let translation = provider
        .translate_code(
            "A&B + #1",
            "http://x/source?code=a+b",
            Some("http://x/map?one=1&two=2|1+2"),
        )
        .await
        .unwrap();
    assert!(translation.success);
    assert_eq!(translation.message.as_deref(), Some("Two mappings"));
    assert_eq!(translation.targets.len(), 2);
    let first = &translation.targets[0];
    assert_eq!(first.code, "H");
    assert_eq!(first.system, "http://target");
    assert_eq!(first.display.as_deref(), Some("House"));
    assert!(matches!(first.equivalence, EquivalenceLevel::Equivalent));
    let second = &translation.targets[1];
    assert_eq!(second.code, "X");
    assert!(matches!(second.equivalence, EquivalenceLevel::Narrower));
}

#[tokio::test]
async fn translate_distinguishes_no_match_from_failure() {
    let provider = HttpTerminologyProvider::new(serve(3, |line, _| {
        assert!(!line.contains("url="));
        if line.contains("code=absent") {
            (
                200,
                json!({"resourceType":"Parameters","parameter":[
                    {"name":"message","valueString":"No mapping"},
                    {"name":"result","valueBoolean":false}
                ]}),
            )
        } else {
            (
                if line.contains("code=outcome") {
                    200
                } else {
                    422
                },
                json!({"resourceType":"OperationOutcome","issue":[
                    {"severity":"error","code":"invalid","diagnostics":"Map is invalid"}]}),
            )
        }
    }))
    .unwrap();
    let absent = provider
        .translate_code("absent", "http://x", None)
        .await
        .unwrap();
    assert!(!absent.success);
    assert!(absent.targets.is_empty());
    assert_eq!(absent.message.as_deref(), Some("No mapping"));
    for (code, status) in [("error", "422"), ("outcome", "200")] {
        let err = provider
            .translate_code(code, "http://x", None)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(status) && err.contains("Map is invalid"),
            "{err}"
        );
    }
}

#[tokio::test]
async fn translate_rejects_success_without_a_coding() {
    let provider = HttpTerminologyProvider::new(serve(1, |_, _| {
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
                {"name":"result","valueBoolean":true}
            ]}),
        )
    }))
    .unwrap();
    assert!(
        provider
            .translate_code("source", "http://x", None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn strict_expansions_keep_the_resource_and_tell_unknown_from_failure() {
    let provider = HttpTerminologyProvider::new(serve(4, answer)).unwrap();
    assert!(provider.endpoint().unwrap().starts_with("http://127.0.0.1"));
    match provider
        .expand_valueset_resource("http://x/known", Some("2"), Some(100))
        .await
        .unwrap()
    {
        ExpandedValueSet::Found(value_set) => {
            assert_eq!(value_set["url"], "http://x/known");
            assert_eq!(value_set["version"], "2");
            assert_eq!(value_set["expansion"]["total"], 2);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        provider
            .expand_valueset_resource("http://x/missing", None, None)
            .await
            .unwrap(),
        ExpandedValueSet::Unknown
    ));
    let failure = provider
        .expand_valueset_resource("http://x/broken", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        failure.contains("500") && failure.contains("boom"),
        "{failure}"
    );
    let definition = json!({"resourceType": "ValueSet", "url": "http://x/private", "compose": {}});
    match provider
        .expand_valueset_definition(&definition, Some(10))
        .await
        .unwrap()
    {
        ExpandedValueSet::Found(value_set) => assert_eq!(value_set["url"], "http://x/private"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_summary_expansion_flattens_and_fails_loudly() {
    let provider = HttpTerminologyProvider::new(serve(3, answer)).unwrap();
    let expansion = provider
        .expand_valueset(
            "http://x/known|2",
            Some(&ExpansionParameters {
                filter: None,
                count: Some(100),
                language: None,
            }),
        )
        .await
        .unwrap();
    assert_eq!(expansion.total, Some(2));
    assert_eq!(expansion.contains.len(), 2);
    assert_eq!(expansion.parameters[0].value, "http://s|1");
    // A failure was an empty expansion before; it is an error now.
    assert!(
        provider
            .expand_valueset("http://x/broken", None)
            .await
            .is_err()
    );
    assert!(
        provider
            .expand_valueset("http://x/missing", None)
            .await
            .is_err()
    );
}
