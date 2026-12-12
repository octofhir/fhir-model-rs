use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

use serde_json::{Value, json};

use super::*;

/// A one-request-per-connection HTTP server answering by request line.
fn serve(
    count: usize,
    mut answer: impl FnMut(&str, &str) -> (u16, Value) + Send + 'static,
) -> String {
    serve_with_headers(count, move |line, body, _| answer(line, body))
}

fn serve_with_headers(
    count: usize,
    mut answer: impl FnMut(&str, &str, &str) -> (u16, Value) + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming().take(count) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut length = 0;
            let mut headers = String::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                headers.push_str(&header);
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let (status, reply) =
                answer(&request_line, &String::from_utf8(body).unwrap(), &headers);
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

#[tokio::test]
async fn validation_round_trips_versioned_uris_codes_and_displays() {
    let provider = HttpTerminologyProvider::new(serve(3, |line, _| {
        let endpoint = request_url(line);
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        assert_eq!(query["code"], "A+ & #2");
        match endpoint.path() {
            "/CodeSystem/$validate-code" => {
                assert_eq!(query.len(), 3);
                assert_eq!(query["url"], "http://x/s?x=1&y=2");
                assert_eq!(query["version"], "v+2");
            }
            "/ValueSet/$validate-code" => {
                assert_eq!(query["url"], "http://x/v?x=1&y=2");
                assert_eq!(query["valueSetVersion"], "v+2");
                if let Some(system) = query.get("system") {
                    assert_eq!(system, "http://x/s?x=1&y=2");
                    assert_eq!(query["display"], "Код A+B & C#");
                    assert!(!query.contains_key("inferSystem"));
                } else {
                    assert_eq!(query["inferSystem"], "true");
                    assert!(!query.contains_key("display"));
                }
            }
            _ => panic!("unexpected endpoint {endpoint}"),
        }
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
                {"name":"message","valueString":"Updated display"},
                {"name":"display","valueString":"New display"},
                {"name":"result","valueBoolean":true}
            ]}),
        )
    }))
    .unwrap();
    let system = "http://x/s?x=1&y=2";
    let value_set = "http://x/v?x=1&y=2|v+2";
    assert!(
        provider
            .validate_code("A+ & #2", system, Some("v+2"))
            .await
            .unwrap()
    );
    let reply = provider
        .validate_code_vs(value_set, Some(system), "A+ & #2", Some("Код A+B & C#"))
        .await
        .unwrap();
    assert!(reply.result);
    assert_eq!(reply.display.as_deref(), Some("New display"));
    assert_eq!(reply.message.as_deref(), Some("Updated display"));
    assert!(
        provider
            .validate_code_vs(value_set, None, "A+ & #2", None)
            .await
            .unwrap()
            .result
    );
}

#[tokio::test]
async fn explicit_rejections_differ_from_broken_validation() {
    let provider = HttpTerminologyProvider::new(serve(12, |line, _| {
        let endpoint = request_url(line);
        let (_, code) = endpoint
            .query_pairs()
            .find(|(key, _)| key == "code")
            .unwrap();
        let param = json!({"name":"result","valueBoolean":false});
        let outcome = json!({"resourceType":"OperationOutcome","issue":[
            {"severity":"error","code":"exception","diagnostics":"Temporarily unavailable"}]});
        let parameter = match code.as_ref() {
            "invalid" => json!([param]),
            "missing" => json!([{"name":"message","valueString":"Missing result"}]),
            "duplicate" => json!([param, param]),
            "wrong" => json!([{"name":"result","valueString":"false"}]),
            "error" => return (503, outcome),
            "outcome" => return (200, outcome),
            _ => unreachable!(),
        };
        (
            200,
            json!({"resourceType":"Parameters","parameter":parameter}),
        )
    }))
    .unwrap();
    assert!(
        !provider
            .validate_code("invalid", "http://x/s", None)
            .await
            .unwrap()
    );
    assert!(
        !provider
            .validate_code_vs("http://x/v", None, "invalid", None)
            .await
            .unwrap()
            .result
    );
    for code in ["error", "outcome", "duplicate", "missing", "wrong"] {
        let cs = provider
            .validate_code(code, "http://x/s", None)
            .await
            .unwrap_err();
        let vs = provider
            .validate_code_vs("http://x/v", None, code, None)
            .await
            .unwrap_err();
        if code == "error" || code == "outcome" {
            for err in [cs, vs] {
                assert!(err.to_string().contains("Temporarily unavailable"), "{err}");
            }
        }
    }
}

#[tokio::test]
async fn subsumption_only_returns_a_recognized_server_outcome() {
    let provider = HttpTerminologyProvider::new(serve(7, |line, _| {
        let endpoint = request_url(line);
        assert_eq!(endpoint.path(), "/CodeSystem/$subsumes");
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        assert_eq!(query["codeA"], "A+ & B#");
        assert_eq!(query["system"], "http://x/s?x=1&y=2");
        let outcome = &query["codeB"];
        if outcome == "error" {
            return (
                500,
                json!({"resourceType":"OperationOutcome","issue":[
                {"code":"exception","details":{"text":"Relationship check failed"}}]}),
            );
        }
        if outcome == "missing" {
            return (200, json!({"resourceType":"Parameters"}));
        }
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
            {"name":"outcome","valueCode":outcome}]}),
        )
    }))
    .unwrap();
    let compare = |code| provider.subsumes("http://x/s?x=1&y=2", "A+ & B#", code);
    use SubsumptionOutcome::*;
    assert!(matches!(
        compare("subsumes").await.unwrap().outcome,
        Subsumes
    ));
    assert!(matches!(
        compare("subsumed-by").await.unwrap().outcome,
        SubsumedBy
    ));
    assert!(matches!(
        compare("equivalent").await.unwrap().outcome,
        Equivalent
    ));
    assert!(matches!(
        compare("not-subsumed").await.unwrap().outcome,
        NotSubsumed
    ));
    assert!(compare("other").await.is_err());
    assert!(compare("missing").await.is_err());
    assert!(
        compare("error")
            .await
            .unwrap_err()
            .to_string()
            .contains("Relationship check failed")
    );
}

#[tokio::test]
async fn lookup_encodes_repeated_filters_and_preserves_typed_values() {
    let provider = HttpTerminologyProvider::new(serve(1, |line, _| {
        let endpoint = request_url(line);
        assert_eq!(endpoint.path(), "/CodeSystem/$lookup");
        let query: Vec<_> = endpoint.query_pairs().collect();
        for (name, expected) in [("code","A+B #1"), ("version","v+&2"), ("system","http://x?x=1&y=2")] {
            assert!(query.iter().any(|(k,v)| k == name && v == expected), "{query:?}");
        }
        let filters: Vec<_> = query.iter().filter(|(k,_)| k == "property").map(|(_,v)|v.as_ref()).collect();
        assert_eq!(filters, ["weight", "group+name & type"]);
        (200, json!({"resourceType":"Parameters","parameter":[
            {"name":"name","valueString":"Example"},
            {"name":"display","valueString":"Concept A"},
            {"name":"property","part":[
                {"name":"value","valueDecimal":2.75},
                {"name":"code","valueCode":"weight"}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"position"},
                {"name":"value","valueInteger":-3}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"active"},
                {"name":"value","valueBoolean":false}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"parent"},
                {"name":"value","valueCoding":{"system":"urn:example:parent","code":"P","display":"Parent"}}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"effective"},
                {"name":"value","valueDateTime":"2025-12-24"}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"kind"},
                {"name":"value","valueCode":"name"}]},
            {"name":"property","part":[
                {"name":"code","valueCode":"definition"},
                {"name":"value","valueString":"A definition"}]}
        ]}))
    })).unwrap();
    let result = provider
        .lookup_code(
            "http://x?x=1&y=2",
            "A+B #1",
            Some("v+&2"),
            Some(vec!["weight", "group+name & type"]),
        )
        .await
        .unwrap();
    assert_eq!(result.display.as_deref(), Some("Concept A"));
    assert_eq!(result.definition.as_deref(), Some("A definition"));
    let properties = result.properties;
    assert_eq!(properties.len(), 7);
    for (index, kind, value) in [
        (0, "decimal", "2.75"),
        (1, "integer", "-3"),
        (2, "boolean", "false"),
        (4, "dateTime", "2025-12-24"),
        (5, "code", "name"),
        (6, "string", "A definition"),
    ] {
        assert_eq!(properties[index].property_type.as_deref(), Some(kind));
        assert_eq!(properties[index].value, value);
    }
    assert_eq!(properties[0].code, "weight");
    assert_eq!(properties[3].property_type.as_deref(), Some("Coding"));
    let parent: Value = serde_json::from_str(&properties[3].value).unwrap();
    assert_eq!(
        parent,
        json!({"system":"urn:example:parent","code":"P","display":"Parent"})
    );
}

#[tokio::test]
async fn lookup_has_no_fabricated_value_on_broken_or_grouped_properties() {
    let provider = HttpTerminologyProvider::new(serve(5, |line, _| {
        if line.contains("code=error") {
            return (
                404,
                json!({"resourceType":"OperationOutcome","issue":[
                {"severity":"error","code":"not-found","diagnostics":"Unknown code"}]}),
            );
        }
        if line.contains("code=empty") {
            return (200, json!({"resourceType":"Parameters","parameter":[]}));
        }
        let mut parts = vec![json!({"name":"code","valueCode":"test"})];
        if line.contains("code=wrong") {
            parts.push(json!({"name":"value","valueInteger":false}));
        } else if line.contains("code=ambiguous") {
            parts.push(json!({"name":"value","valueString":"one","valueCode":"two"}));
        } else {
            parts.push(json!({"name":"subproperty","part":[
                {"name":"code","valueCode":"sub"},
                {"name":"value","valueString":"nested"}]}));
        }
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
            {"name":"display","valueString":"A"},
            {"name":"property","part":parts}]}),
        )
    }))
    .unwrap();
    let lookup = |code| provider.lookup_code("http://x", code, None, None);
    let err = lookup("error").await.unwrap_err().to_string();
    assert!(err.contains("404") && err.contains("Unknown code"), "{err}");
    for code in ["empty", "wrong", "ambiguous"] {
        assert!(lookup(code).await.is_err(), "{code}");
    }
    let concept = lookup("group").await.unwrap();
    assert_eq!(concept.display.as_deref(), Some("A"));
    assert!(concept.properties.is_empty());
}

#[tokio::test]
async fn expansion_walks_each_subtree_in_server_order_and_keeps_query_filters() {
    let provider = HttpTerminologyProvider::new(serve(1, |line,_| {
        let endpoint = request_url(line);
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        assert_eq!(query["url"], "http://x/v?x=1&y=2");
        assert_eq!(query["valueSetVersion"], "v+2");
        assert_eq!(query["filter"], "A+C & B#");
        assert_eq!(query["displayLanguage"], "de-CH");
        assert_eq!(query["count"], "5");
        (200,json!({"resourceType":"ValueSet","expansion":{
            "total":9,"offset":0,"timestamp":"2026-01-01T00:00:00Z",
            "contains":[
                {"system":"urn:s","code":"a","contains":[
                    {"system":"urn:s","code":"aa","contains":[{"system":"urn:s","code":"aaa"}]}]},
                {"display":"heading","abstract":true,"contains":[{"system":"urn:s","code":"b"}]},
                {"system":"urn:s","code":"c"}
            ]
        }}))
    })).unwrap();
    let options = ExpansionParameters {
        filter: Some("A+C & B#".into()),
        language: Some("de-CH".into()),
        count: Some(5),
    };
    let result = provider
        .expand_valueset("http://x/v?x=1&y=2|v+2", Some(&options))
        .await
        .unwrap();
    assert_eq!(result.total, Some(9));
    assert_eq!(result.timestamp.as_deref(), Some("2026-01-01T00:00:00Z"));
    let codes: Vec<_> = result.contains.iter().map(|c| c.code.as_str()).collect();
    assert_eq!(codes, ["a", "aa", "aaa", "b", "c"]);
}

#[tokio::test]
async fn broken_expansions_never_look_like_empty_membership_or_unknown_canonicals() {
    let provider = HttpTerminologyProvider::new(serve(7, |line, _| {
        let endpoint = request_url(line);
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        let expansion = match query["url"].as_ref() {
            "urn:null" => Value::Null,
            "urn:overflow" => json!({"total":4_294_967_296_u64}),
            "urn:negative" => json!({"total":-1}),
            "urn:shape" => json!({"contains":{"code":"a"}}),
            "urn:nested" => json!({"contains":[{"contains":42}]}),
            "urn:code" => json!({"contains":[{"code":false}]}),
            "urn:failed" => {
                return (
                    503,
                    json!({"resourceType":"OperationOutcome","issue":[
                {"severity":"error","code":"not-found","diagnostics":"Backend unavailable"}]}),
                );
            }
            _ => unreachable!(),
        };
        (
            200,
            json!({"resourceType":"ValueSet","expansion":expansion}),
        )
    }))
    .unwrap();
    for canonical in [
        "urn:null",
        "urn:overflow",
        "urn:negative",
        "urn:shape",
        "urn:nested",
        "urn:code",
    ] {
        assert!(
            provider.expand_valueset(canonical, None).await.is_err(),
            "{canonical}"
        );
    }
    let error = provider
        .expand_valueset_resource("urn:failed", None, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("503") && error.contains("Backend unavailable"),
        "{error}"
    );
}

#[tokio::test]
async fn strict_expansion_separates_canonical_versions_and_rejects_conflicts() {
    let provider = HttpTerminologyProvider::new(serve(2, |line, _| {
        let endpoint = request_url(line);
        let query: std::collections::HashMap<_, _> = endpoint.query_pairs().collect();
        assert_eq!(query["url"], "urn:vs");
        assert_eq!(query["count"], "0");
        let mut body = json!({"resourceType":"ValueSet","expansion":{"total":11}});
        if query["valueSetVersion"] == "wrong" {
            body["version"] = json!("other");
        } else {
            assert_eq!(query["valueSetVersion"], "v+2");
        }
        (200, body)
    }))
    .unwrap();
    let ExpandedValueSet::Found(resource) = provider
        .expand_valueset_resource("urn:vs|v+2", None, Some(0))
        .await
        .unwrap()
    else {
        panic!("expected metadata")
    };
    assert_eq!(resource["version"], "v+2");
    assert_eq!(resource["url"], "urn:vs");
    assert_eq!(resource["expansion"]["total"], 11);
    assert!(
        provider
            .expand_valueset_resource("urn:vs", Some("wrong"), Some(0))
            .await
            .is_err()
    );
    let err = provider
        .expand_valueset_resource("urn:vs|v1", Some("v2"), None)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("conflicting"), "{err}");
}

#[tokio::test]
async fn inline_expansion_preserves_definition_and_never_treats_failure_as_unknown() {
    let provider = HttpTerminologyProvider::new(serve(2, |line, body| {
        assert!(line.starts_with("POST /ValueSet/$expand "));
        let payload: Value = serde_json::from_str(body).unwrap();
        assert_eq!(payload["resourceType"], "Parameters");
        assert_eq!(payload["parameter"][0]["name"], "valueSet");
        let definition = &payload["parameter"][0]["resource"];
        assert_eq!(definition["compose"]["include"][0]["system"], "urn:system");
        assert_eq!(
            payload["parameter"][1],
            json!({"name":"count","valueInteger":0})
        );
        if definition["version"] == "missing" {
            return (
                422,
                json!({"resourceType":"OperationOutcome","issue":[
                {"severity":"error","code":"not-found","diagnostics":"Unknown system"}]}),
            );
        }
        (
            200,
            json!({"resourceType":"ValueSet","expansion":{"total":11}}),
        )
    }))
    .unwrap();
    let mut value_set = json!({"resourceType":"ValueSet","url":"urn:v","version":"v1",
        "compose":{"include":[{"system":"urn:system"}]}});
    let ExpandedValueSet::Found(reply) = provider
        .expand_valueset_definition(&value_set, Some(0))
        .await
        .unwrap()
    else {
        panic!("expected server metadata")
    };
    assert_eq!(reply["version"], "v1");
    assert_eq!(reply["url"], "urn:v");
    value_set["version"] = json!("missing");
    let err = provider
        .expand_valueset_definition(&value_set, Some(0))
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("422") && err.contains("Unknown system"),
        "{err}"
    );
}

#[test]
fn provider_debug_omits_bearer_tokens_and_url_credentials() {
    let provider = HttpTerminologyProvider::new(
        "https://user:local-secret@example.org/fhir?key=private-key".into(),
    )
    .unwrap()
    .with_auth_token("sample-bearer".into());
    let output = format!("{provider:?}");
    for secret in ["local-secret", "private-key", "sample-bearer"] {
        assert!(
            !output.contains(secret),
            "debug output exposed a credential"
        );
    }
}

#[tokio::test]
async fn connection_requires_fhir_metadata_and_reports_the_software_version() {
    let mut responses = [
        (200,json!({"resourceType":"CapabilityStatement","fhirVersion":"4.0.1","software":{"name":"Test","version":"2.7.1"}})),
        (200,json!({"resourceType":"CapabilityStatement","fhirVersion":"5.0.0"})),
        (200,json!({"resourceType":"Patient"})),
        (200,json!({"resourceType":"OperationOutcome","issue":[{"diagnostics":"Sign in required"}]})),
        (503,json!({"resourceType":"OperationOutcome","issue":[{"details":{"text":"Offline"}}]})),
    ].into_iter();
    let provider = HttpTerminologyProvider::new(serve(responses.len(), move |line, _| {
        assert_eq!(request_url(line).path(), "/metadata");
        responses.next().unwrap()
    }))
    .unwrap();
    let status = provider.test_connection().await.unwrap();
    assert!(status.connected && status.error.is_none());
    assert_eq!(status.server_version.as_deref(), Some("2.7.1"));
    assert!(status.response_time_ms.is_some());
    let status = provider.test_connection().await.unwrap();
    assert!(status.connected && status.server_version.is_none());
    for detail in ["CapabilityStatement", "Sign in required", "Offline"] {
        let status = provider.test_connection().await.unwrap();
        assert!(!status.connected);
        assert!(status.error.unwrap().contains(detail));
    }
}

#[cfg(feature = "caching")]
#[tokio::test]
async fn default_provider_applies_auth_and_isolates_cached_results_by_identity() {
    let mut expected = [
        None,
        Some("Bearer first"),
        Some("Bearer second"),
        Some("Bearer second"),
    ]
    .into_iter();
    let url = serve_with_headers(expected.len(), move |line, _, headers| {
        let authorization = headers.lines().find_map(|header| {
            let (name, value) = header.split_once(':')?;
            name.eq_ignore_ascii_case("authorization")
                .then(|| value.trim())
        });
        assert_eq!(authorization, expected.next().unwrap());
        if line.starts_with("POST") {
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("content-type: application/fhir+json")
            );
            return (
                200,
                json!({"resourceType":"ValueSet","expansion":{"total":0}}),
            );
        }
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
            {"name":"result","valueBoolean":authorization==Some("Bearer first")}]}),
        )
    });
    let provider = DefaultTerminologyProvider::with_server(&url).unwrap();
    assert!(
        !provider
            .validate_code("a", "urn:system", None)
            .await
            .unwrap()
    );
    let provider = provider.with_auth("first".into());
    assert!(
        provider
            .validate_code("a", "urn:system", None)
            .await
            .unwrap()
    );
    assert!(
        provider
            .validate_code("a", "urn:system", None)
            .await
            .unwrap()
    );
    let provider = provider.with_auth("second".into());
    assert!(
        !provider
            .validate_code("a", "urn:system", None)
            .await
            .unwrap()
    );
    assert!(matches!(
        provider
            .expand_valueset_definition(&json!({"resourceType":"ValueSet"}), None)
            .await
            .unwrap(),
        ExpandedValueSet::Found(_)
    ));
}

#[cfg(feature = "caching")]
#[tokio::test]
async fn a_valid_code_can_be_excluded_from_the_valueset_with_the_same_url() {
    let url = serve(2, |line, _| {
        let is_code_system = line.starts_with("GET /CodeSystem/");
        (
            200,
            json!({"resourceType":"Parameters","parameter":[
            {"name":"result","valueBoolean":is_code_system}]}),
        )
    });
    let provider = DefaultTerminologyProvider::with_server(&url).unwrap();
    for _ in 0..2 {
        assert!(
            !provider
                .validate_code_vs("urn:example", None, "code", None)
                .await
                .unwrap()
                .result
        );
        assert!(
            provider
                .validate_code("code", "urn:example", None)
                .await
                .unwrap()
        );
    }
}

#[cfg(feature = "caching")]
#[tokio::test]
async fn concurrent_cache_misses_share_one_request_for_each_operation() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let url = serve(4, move |line, _| {
        observed.fetch_add(1, Ordering::SeqCst);
        let reply = match request_url(line).path() {
            "/CodeSystem/$validate-code" | "/ValueSet/$validate-code" => {
                json!({"resourceType":"Parameters","parameter":[{"name":"result","valueBoolean":true}]})
            }
            "/CodeSystem/$lookup" => {
                json!({"resourceType":"Parameters","parameter":[{"name":"display","valueString":"Example"}]})
            }
            "/ValueSet/$expand" => {
                json!({"resourceType":"ValueSet","expansion":{"total":1,"contains":[{"system":"urn:s","code":"a"}]}})
            }
            _ => unreachable!(),
        };
        (200, reply)
    });
    let provider = DefaultTerminologyProvider::with_server(&url).unwrap();
    let check = || async {
        assert!(provider.validate_code("a", "urn:s", None).await.unwrap());
        let membership = provider
            .validate_code_vs("urn:v", Some("urn:s"), "a", None)
            .await
            .unwrap();
        assert!(membership.result);
        let lookup = provider
            .lookup_code("urn:s", "a", None, None)
            .await
            .unwrap();
        assert_eq!(lookup.display.as_deref(), Some("Example"));
        let expansion = provider.expand_valueset("urn:v", None).await.unwrap();
        assert_eq!(expansion.contains[0].code, "a");
    };
    tokio::join!(check(), check(), check());
    let lookup = provider
        .lookup_code_shared("urn:s", "a", None)
        .await
        .unwrap();
    let mut owned = provider
        .lookup_code("urn:s", "a", None, None)
        .await
        .unwrap();
    owned.display = None;
    let again = provider
        .lookup_code_shared("urn:s", "a", None)
        .await
        .unwrap();
    assert!(Arc::ptr_eq(&lookup, &again));
    assert_eq!(again.display.as_deref(), Some("Example"));
    let shared = provider.expand_valueset_shared("urn:v").await.unwrap();
    let mut owned = provider.expand_valueset("urn:v", None).await.unwrap();
    owned.contains.clear();
    let again = provider.expand_valueset_shared("urn:v").await.unwrap();
    assert!(Arc::ptr_eq(&shared, &again));
    assert_eq!(again.contains[0].code, "a");
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}

#[cfg(feature = "caching")]
#[tokio::test]
async fn concurrent_failures_are_shared_but_never_enter_the_cache() {
    let mut first = true;
    let url = serve(2, move |_, _| {
        if std::mem::take(&mut first) {
            (
                503,
                json!({"resourceType":"OperationOutcome","issue":[{"diagnostics":"Please retry"}]}),
            )
        } else {
            (
                200,
                json!({"resourceType":"Parameters","parameter":[{"name":"result","valueBoolean":false}]}),
            )
        }
    });
    let provider = DefaultTerminologyProvider::with_server(&url).unwrap();
    let check = || provider.validate_code("a", "urn:s", None);
    let (a, b, c) = tokio::join!(check(), check(), check());
    for result in [a, b, c] {
        let crate::ModelError::ValidationError { message } = result.unwrap_err() else {
            panic!("expected original validation error")
        };
        assert!(message.contains("Please retry"), "{message}");
    }
    assert!(!check().await.unwrap());
    assert!(!check().await.unwrap());
}

#[tokio::test]
async fn configured_endpoint_keeps_the_path_and_query_for_every_operation() {
    let server = serve(3, |line, _| {
        let target = request_url(line);
        let query: std::collections::HashMap<_, _> = target.query_pairs().collect();
        assert_eq!(query["tenant"], "one + two");
        match target.path() {
            "/fhir%20gateway/r4/metadata" => (200, json!({"resourceType": "CapabilityStatement"})),
            "/fhir%20gateway/r4/CodeSystem/$validate-code" => {
                assert_eq!(query["code"], "a?b & c");
                (
                    200,
                    json!({"resourceType":"Parameters","parameter":[{"name":"result","valueBoolean":true}]}),
                )
            }
            "/fhir%20gateway/r4/ValueSet/$expand" => {
                assert!(line.starts_with("POST "));
                (
                    200,
                    json!({"resourceType":"ValueSet","expansion":{"total":0}}),
                )
            }
            other => panic!("unexpected endpoint {other}"),
        }
    });
    let endpoint = format!("{server}/fhir%20gateway/r4");
    let provider =
        HttpTerminologyProvider::new(format!("{endpoint}///?tenant=one+%2B+two")).unwrap();
    assert_eq!(provider.endpoint(), Some(endpoint.as_str()));
    assert!(provider.test_connection().await.unwrap().connected);
    assert!(
        provider
            .validate_code("a?b & c", "urn:test", None)
            .await
            .unwrap()
    );
    let definition = json!({"resourceType":"ValueSet", "url":"urn:test", "status":"active"});
    assert!(matches!(
        provider
            .expand_valueset_definition(&definition, None)
            .await
            .unwrap(),
        ExpandedValueSet::Found(_)
    ));
}

#[tokio::test]
async fn configured_endpoint_is_safe_to_use_in_provenance_and_errors() {
    let server = serve(1, |_, _| (404, json!({"resourceType":"OperationOutcome"})));
    let url = format!(
        "{}/fhir?key=private-key",
        server.replacen("http://", "http://user:secret@", 1)
    );
    let provider = HttpTerminologyProvider::new(url).unwrap();
    let error = provider
        .expand_valueset("urn:missing", None)
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(provider.endpoint().unwrap(), format!("{server}/fhir"));
    for secret in ["private-key", "secret", "user:"] {
        assert!(!error.contains(secret));
    }
}

#[test]
fn configured_endpoint_rejects_malformed_or_non_http_bases() {
    for input in [
        "not a URL",
        "file:///fhir",
        "urn:system",
        "https://example.org/#fragment",
    ] {
        assert!(matches!(
            HttpTerminologyProvider::new(input.to_owned()),
            Err(crate::error::ModelError::InvalidConfiguration { .. })
        ));
    }
}

#[tokio::test]
async fn configured_endpoint_reuses_the_supplied_client_settings() {
    let server = serve_with_headers(1, |_, _, headers| {
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("user-agent: app-test/1")
        );
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("accept: application/fhir+json")
        );
        (200, json!({"resourceType":"CapabilityStatement"}))
    });
    let client = reqwest::Client::builder()
        .user_agent("app-test/1")
        .build()
        .unwrap();
    let provider = HttpTerminologyProvider::with_client(server, client).unwrap();
    assert!(provider.test_connection().await.unwrap().connected);
}

#[tokio::test]
async fn expansion_rejects_malformed_members_before_returning_a_summary_or_resource() {
    for invalid in [
        json!({}),
        json!({"abstract":true}),
        json!({"display":"not a group"}),
        json!({"display":"heading","abstract":true,"contains":[{"code":"a"}]}),
        json!({"system":"","code":"a"}),
        json!({"system":"urn:s","code":" "}),
        json!({"system":"urn:s","code":"a","inactive":"false"}),
        json!({"system":"urn:s","code":"a","abstract":42}),
    ] {
        let bad = invalid.clone();
        let provider = HttpTerminologyProvider::new(serve(2, move |_, _| {
            (
                200,
                json!({"resourceType":"ValueSet","expansion":{"contains":[bad]}}),
            )
        }))
        .unwrap();
        assert!(
            provider.expand_valueset("urn:example", None).await.is_err(),
            "{invalid}"
        );
        assert!(
            provider
                .expand_valueset_resource("urn:example", None, None)
                .await
                .is_err(),
            "{invalid}"
        );
    }
}

#[tokio::test]
async fn expansion_does_not_relabel_a_different_value_set() {
    let provider = HttpTerminologyProvider::new(serve(3, |_, _| {
        (
            200,
            json!({"resourceType":"ValueSet","url":"urn:other","expansion":{"total":0}}),
        )
    }))
    .unwrap();
    let expected = json!({"resourceType":"ValueSet","url":"urn:example"});
    assert!(provider.expand_valueset("urn:example", None).await.is_err());
    assert!(
        provider
            .expand_valueset_resource("urn:example", None, None)
            .await
            .is_err()
    );
    assert!(
        provider
            .expand_valueset_definition(&expected, None)
            .await
            .is_err()
    );
}
