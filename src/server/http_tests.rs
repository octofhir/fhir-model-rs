use super::*;
use crate::http_fixture::{request_url, serve_with_headers};
use serde_json::json;

fn bundle() -> JsonValue {
    json!({"resourceType":"Bundle","type":"searchset","total":1,
        "entry":[{"resource":{"resourceType":"Patient","id":"example"}}]})
}

// Exercise the same JSON boundary used by %server.search: a string or a
// Parameters resource in, and the server's complete Bundle out.
#[tokio::test]
async fn search_preserves_repeated_filters_in_get_and_post() {
    let base = serve_with_headers(4, |line, body, headers| {
        let url = request_url(line);
        let headers = headers.to_ascii_lowercase();
        assert!(headers.contains("accept: application/fhir+json"));
        let fields = if line.starts_with("POST ") {
            assert_eq!(url.path(), "/fhir/_search");
            assert!(headers.contains("content-type: application/x-www-form-urlencoded"));
            assert_eq!(url.query(), Some("tenant=a%2Bb"));
            let mut decoded = url;
            decoded.set_query(Some(body));
            decoded.query_pairs().into_owned().collect::<Vec<_>>()
        } else {
            assert!(line.starts_with("GET "));
            assert_eq!(url.path(), "/fhir");
            assert!(body.is_empty());
            let mut fields = url.query_pairs().into_owned();
            assert_eq!(fields.next().unwrap(), ("tenant".into(), "a+b".into()));
            fields.collect::<Vec<_>>()
        };
        assert_eq!(
            fields,
            [
                ("_type".into(), "Patient,Person".into()),
                ("name".into(), "Иван & Юля".into()),
                ("phone".into(), "+123".into()),
                ("name".into(), "Smith + Jones".into()),
                ("active".into(), "false".into()),
                ("_count".into(), "10".into()),
            ]
        );
        (200, bundle())
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir/?tenant=a%2Bb")).unwrap();
    let string = json!(
        "_type=Patient%2CPerson&name=Иван+%26+Юля&phone=%2B123&name=Smith+%2B+Jones&active=false&_count=10"
    );
    let parameters = json!({"resourceType":"Parameters","parameter":[
        {"name":"_type","valueString":"Patient,Person"},
        {"name":"name","valueString":"Иван & Юля"},
        {"name":"phone","valueString":"+123"},
        {"name":"name","valueString":"Smith + Jones"},
        {"name":"active","valueBoolean":false},
        {"name":"_count","valueInteger":10},
    ]});
    for query in [&string, &parameters] {
        for post in [false, true] {
            let reply = provider.search(post, query).await.unwrap().unwrap();
            assert_eq!(reply, bundle());
        }
    }
}

#[tokio::test]
async fn typed_post_search_never_uses_the_create_endpoint() {
    let base = serve_with_headers(2, |line, body, _| {
        let mut target = request_url(line);
        if line.starts_with("POST ") {
            assert_eq!(target.path(), "/r4/Patient/_search");
            assert!(target.query().is_none());
            target.set_query(Some(body));
        } else {
            assert_eq!(target.path(), "/r4/Patient");
        }
        let filters: Vec<_> = target.query_pairs().into_owned().collect();
        assert_eq!(filters.len(), 3);
        assert!(filters.contains(&("identifier".into(), "http://x|a&b+#".into())));
        assert!(filters.contains(&("identifier".into(), "http://x|other".into())));
        assert!(filters.contains(&("_count".into(), "5".into())));
        (200, bundle())
    });
    let provider = HttpServerProvider::new(format!("{base}/r4/")).unwrap();
    let input = json!({"resourceType":"Patient","identifier":["http://x|a&b+#","http://x|other"],"_count":5});
    for post in [true, false] {
        assert_eq!(provider.search(post, &input).await.unwrap(), Some(bundle()));
    }
}

#[tokio::test]
async fn invalid_search_filters_are_never_silently_omitted() {
    let provider = HttpServerProvider::new("http://127.0.0.1:1".into()).unwrap();
    for input in [
        json!({"resourceType":"Parameters","parameter":[{"name":"x","part":[]}]}),
        json!({"resourceType":"Parameters","parameter":[{"name":"x","valueString":"a","valueCode":"b"}]}),
        json!({"resourceType":"../Patient","name":"a"}),
        json!({"identifier":{"system":"urn:id","value":"a"}}),
        json!({"name":[]}),
        json!("=bad"),
    ] {
        assert!(
            matches!(
                provider.search(false, &input).await,
                Err(crate::ModelError::ValidationError { .. })
            ),
            "{input}"
        );
    }
}

#[tokio::test]
async fn search_distinguishes_a_missing_endpoint_from_a_failure_and_an_empty_bundle() {
    let mut replies = [
        (404, json!({"resourceType":"OperationOutcome"})),
        (410, json!({"resourceType":"OperationOutcome"})),
        (400, json!({"resourceType":"OperationOutcome"})),
        (401, json!({"resourceType":"OperationOutcome"})),
        (500, json!({"resourceType":"OperationOutcome"})),
        (200, json!({"resourceType":"Patient"})),
        (
            200,
            json!({"resourceType":"Bundle","type":"searchset","total":0}),
        ),
    ]
    .into_iter();
    let base = serve_with_headers(replies.len(), move |_, _, _| replies.next().unwrap());
    let provider = HttpServerProvider::new(base).unwrap();
    let input = json!("name=example");
    for post in [false, true] {
        assert!(provider.search(post, &input).await.unwrap().is_none());
    }
    for status in ["400", "401", "500"] {
        let error = provider
            .search(false, &input)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(status), "{error}");
    }
    assert!(provider.search(true, &input).await.is_err());
    let empty = provider.search(false, &input).await.unwrap().unwrap();
    assert_eq!(empty["total"], 0);
}

#[tokio::test]
async fn search_transport_failures_do_not_include_the_request_query() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || drop(listener.accept().unwrap()));
    let provider = HttpServerProvider::new(format!("http://{address}/fhir")).unwrap();
    let error = provider
        .search(false, &json!("identifier=sample-private-value"))
        .await
        .unwrap_err()
        .to_string();
    worker.join().unwrap();
    assert!(!error.contains("sample-private-value"));
}
