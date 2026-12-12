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

#[tokio::test]
async fn rest_paths_preserve_the_gateway_and_encode_each_segment_and_filter() {
    let base = serve_with_headers(3, |line, body, _| {
        assert!(body.is_empty());
        assert!(line.starts_with("GET "));
        let url = request_url(line);
        let mut query = url.query_pairs().into_owned();
        assert_eq!(query.next().unwrap(), ("tenant".into(), "a+b/".into()));
        match url.path() {
            "/gateway%20v1/r4/Patient/id%2Ffoo%3Fx%23y" => {
                assert_eq!(query.next(), None);
                (200, json!({"resourceType":"Patient"}))
            }
            "/gateway%20v1/r4/metadata" => {
                assert_eq!(
                    query.collect::<Vec<_>>(),
                    [("mode".into(), "normative & more+".into())]
                );
                (200, json!({"resourceType":"CapabilityStatement"}))
            }
            "/gateway%20v1/r4" => {
                assert_eq!(query.collect::<Vec<_>>(), [("name".into(), "Ada".into())]);
                (200, bundle())
            }
            path => panic!("unexpected path {path}"),
        }
    });
    let provider =
        HttpServerProvider::new(format!("{base}/gateway%20v1/r4///?tenant=a%2Bb/")).unwrap();
    assert_eq!(
        provider
            .read("Patient", "id/foo?x#y")
            .await
            .unwrap()
            .unwrap()["resourceType"],
        "Patient"
    );
    assert_eq!(
        provider
            .capabilities(Some("normative & more+"))
            .await
            .unwrap()
            .unwrap()["resourceType"],
        "CapabilityStatement"
    );
    assert_eq!(
        provider.search(false, &json!("name=Ada")).await.unwrap(),
        Some(bundle())
    );
}

#[tokio::test]
async fn write_operations_handle_empty_success_and_keep_gateway_parameters() {
    let mut expected = [
        ("POST", "/fhir/Patient", 201),
        ("PUT", "/fhir/Patient/example", 204),
        ("DELETE", "/fhir/Patient/example", 204),
    ]
    .into_iter();
    let base = serve_with_headers(expected.len(), move |line, body, headers| {
        let (method, path, status) = expected.next().unwrap();
        assert_eq!(line.split_whitespace().next(), Some(method));
        let url = request_url(line);
        assert_eq!(url.path(), path);
        assert_eq!(url.query(), Some("gateway=test"));
        if method != "DELETE" {
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("content-type: application/fhir+json")
            );
            let resource: JsonValue = serde_json::from_str(body).unwrap();
            assert_eq!(resource["resourceType"], "Patient");
        }
        (status, JsonValue::Null)
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir?gateway=test")).unwrap();
    let patient = json!({"resourceType":"Patient","id":"example"});
    assert!(provider.create(&patient).await.unwrap().is_none());
    assert!(provider.update(&patient).await.unwrap().is_none());
    assert!(provider.delete(&patient).await.unwrap());
}

#[tokio::test]
async fn server_provenance_debug_and_transport_errors_omit_credentials_and_query() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || drop(listener.accept().unwrap()));
    let provider = HttpServerProvider::new(format!(
        "http://name:password@{address}/gateway?token=secret"
    ))
    .unwrap();
    let error = provider
        .read("Patient", "private-id")
        .await
        .unwrap_err()
        .to_string();
    worker.join().unwrap();
    assert_eq!(provider.base_url(), format!("http://{address}/gateway"));
    let debug = format!("{provider:?}");
    for text in [error, debug] {
        for hidden in [
            "name",
            "password",
            "token",
            "secret",
            "private-id",
            "gateway",
        ] {
            assert!(!text.contains(hidden), "{text}");
        }
    }
}

#[tokio::test]
async fn everything_accepts_encoded_strings_parameters_flat_maps_and_no_options() {
    let mut index = 0;
    let base = serve_with_headers(4, move |line, _, _| {
        assert!(line.starts_with("GET "));
        let url = request_url(line);
        assert_eq!(url.path(), "/fhir/Patient/123/$everything");
        let mut filters = url.query_pairs().into_owned();
        assert_eq!(filters.next().unwrap(), ("tenant".into(), "a&b".into()));
        if index == 3 {
            assert_eq!(filters.next(), None);
        } else {
            let filters = filters.collect::<Vec<_>>();
            assert_eq!(filters.len(), 4);
            assert!(filters.contains(&("_count".into(), "2".into())));
            assert!(filters.contains(&("_since".into(), "2024-04-02T12:00:00+03:00".into())));
            assert_eq!(
                filters
                    .iter()
                    .filter(|(key, _)| key == "_type")
                    .map(|(_, v)| v.as_str())
                    .collect::<Vec<_>>(),
                ["Observation", "Condition"]
            );
        }
        index += 1;
        (200, bundle())
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir/?tenant=a%26b")).unwrap();
    for input in [
        json!("?_since=2024-04-02T12:00:00%2B03:00&_count=2&_type=Observation&_type=Condition"),
        json!({"resourceType":"Parameters","parameter":[
            {"name":"_type","valueCode":"Observation"},
            {"name":"_since","valueInstant":"2024-04-02T12:00:00+03:00"},
            {"name":"_type","valueCode":"Condition"},
            {"name":"_count","valueInteger":2}
        ]}),
        json!({"_type":["Observation","Condition"],"_since":"2024-04-02T12:00:00+03:00","_count":2}),
        JsonValue::Null,
    ] {
        assert_eq!(
            provider.everything("Patient", "123", &input).await.unwrap(),
            Some(bundle())
        );
    }
}

#[tokio::test]
async fn switching_servers_does_not_copy_the_supplied_clients_private_headers() {
    let old = serve_with_headers(1, |_, _, headers| {
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("x-app-tenant: private")
        );
        (200, json!({"resourceType":"CapabilityStatement"}))
    });
    let new = serve_with_headers(1, |_, _, headers| {
        assert!(!headers.to_ascii_lowercase().contains("x-app-tenant"));
        (200, json!({"resourceType":"CapabilityStatement"}))
    });
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-app-tenant", "private".parse().unwrap());
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .unwrap();
    let provider = HttpServerProvider::with_client(old, client).unwrap();
    let other = provider.with_base_url(&new).unwrap();
    assert!(provider.capabilities(None).await.unwrap().is_some());
    assert!(other.capabilities(None).await.unwrap().is_some());
}

#[tokio::test]
async fn invalid_routes_are_rejected_before_any_request() {
    for base in [
        "not a URL",
        "file:///fhir",
        "https://example.org/fhir#fragment",
    ] {
        assert!(matches!(
            HttpServerProvider::new(base.into()),
            Err(crate::ModelError::InvalidConfiguration { .. })
        ));
    }
    let provider = HttpServerProvider::new("http://127.0.0.1:1".into()).unwrap();
    for id in ["", ".", ".."] {
        assert!(matches!(
            provider.read("Patient", id).await,
            Err(crate::ModelError::ValidationError { .. })
        ));
    }
}

#[tokio::test]
async fn validate_preserves_typed_parameters_while_using_instance_routes_for_updates() {
    let base = serve_with_headers(2, |line, body, _| {
        assert!(line.starts_with("POST "));
        let url = request_url(line);
        assert_eq!(url.query(), Some("tenant=example"));
        let body: JsonValue = serde_json::from_str(body).unwrap();
        let mode = &body["parameter"][1]["valueCode"];
        assert!(mode == "update" || mode == "delete");
        assert_eq!(url.path(), "/fhir/Patient/123/$validate");
        assert_eq!(
            body,
            json!({"resourceType":"Parameters","parameter":[
                {"name":"resource","resource":{"resourceType":"Patient","id":"123"}},
                {"name":"mode","valueCode":mode},
                {"name":"profile","valueCanonical":"http://example.org/profile|2"},
                {"name":"usageContext","valueUsageContext":{"code":{"code":"focus"},"valueCodeableConcept":{"text":"A"}}},
                {"name":"usageContext","valueUsageContext":{"code":{"code":"focus"},"valueCodeableConcept":{"text":"B"}}}
            ]})
        );
        (
            200,
            json!({"resourceType":"OperationOutcome","issue":[{"severity":"error","code":"invalid"}]}),
        )
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir?tenant=example")).unwrap();
    let patient = json!({"resourceType":"Patient","id":"123"});
    let args = json!({"resourceType":"Parameters","parameter":[
        {"name":"profile","valueCanonical":"http://example.org/profile|2"},
        {"name":"usageContext","valueUsageContext":{"code":{"code":"focus"},"valueCodeableConcept":{"text":"A"}}},
        {"name":"usageContext","valueUsageContext":{"code":{"code":"focus"},"valueCodeableConcept":{"text":"B"}}}
    ]});
    for mode in ["update", "delete"] {
        let reply = provider
            .validate(&patient, mode, &args)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply["issue"][0]["severity"], "error");
    }
}

#[tokio::test]
async fn validate_with_a_simple_profile_posts_the_resource_and_encodes_mode_once() {
    let base = serve_with_headers(2, |line, body, _| {
        let url = request_url(line);
        assert!(line.starts_with("POST "));
        assert_eq!(url.path(), "/fhir/Patient/$validate");
        let mut filters = url.query_pairs().into_owned().collect::<Vec<_>>();
        filters.sort();
        assert_eq!(
            filters,
            [
                ("mode".into(), "create".into()),
                (
                    "profile".into(),
                    "http://example.org/profile?x=a+b&v=1|2".into()
                ),
            ]
        );
        assert_eq!(
            serde_json::from_str::<JsonValue>(body).unwrap(),
            json!({"resourceType":"Patient","id":"123"})
        );
        (200, json!({"resourceType":"OperationOutcome"}))
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir")).unwrap();
    let patient = json!({"resourceType":"Patient","id":"123"});
    for args in [
        json!("?profile=http%3A%2F%2Fexample.org%2Fprofile%3Fx%3Da%2Bb%26v%3D1%7C2"),
        json!({"profile":"http://example.org/profile?x=a+b&v=1|2"}),
    ] {
        assert!(
            provider
                .validate(&patient, "create", &args)
                .await
                .unwrap()
                .is_some()
        );
    }
}

#[tokio::test]
async fn validate_rejects_ambiguous_inputs_before_sending() {
    let provider = HttpServerProvider::new("http://127.0.0.1:1".into()).unwrap();
    let patient = json!({"resourceType":"Patient"});
    for (mode, args) in [
        ("update", json!(null)),
        ("delete", json!(null)),
        ("create", json!("mode=update")),
        (
            "create",
            json!({"resourceType":"Parameters","parameter":[{"name":"resource","resource":patient}]}),
        ),
        (
            "create",
            json!({"resourceType":"Parameters","parameter":[{"name":"profile"}]}),
        ),
        ("create", json!({"resourceType":"Patient"})),
    ] {
        assert!(matches!(
            provider.validate(&patient, mode, &args).await,
            Err(crate::ModelError::ValidationError { .. })
        ));
    }
}

#[tokio::test]
async fn apply_forwards_context_and_repeated_subjects_on_the_definition_instance() {
    let base = serve_with_headers(2, |line, body, _| {
        let url = request_url(line);
        assert!(line.starts_with("POST "));
        assert_eq!(url.path(), "/fhir/PlanDefinition/p1/$apply");
        assert_eq!(url.query(), Some("tenant=one"));
        let body: JsonValue = serde_json::from_str(body).unwrap();
        assert_eq!(
            body,
            json!({"resourceType":"Parameters","parameter":[
                {"name":"subject","valueString":"Patient/123"},
                {"name":"encounter","valueString":"Encounter/2"},
                {"name":"subject","valueString":"Practitioner/abc"}
            ]})
        );
        (200, bundle())
    });
    let provider = HttpServerProvider::new(format!("{base}/fhir/?tenant=one")).unwrap();
    let plan = json!({"resourceType":"PlanDefinition","id":"p1"});
    for params in [
        json!("encounter=Encounter%2F2&subject=Practitioner%2Fabc"),
        json!({"encounter":"Encounter/2", "subject":"Practitioner/abc"}),
    ] {
        assert_eq!(
            provider.apply(&plan, "Patient/123", &params).await.unwrap(),
            Some(bundle())
        );
    }
}

#[tokio::test]
async fn apply_an_inline_definition_preserves_typed_parameters() {
    let base = serve_with_headers(2, |line, body, _| {
        let path = request_url(line);
        let (kind, name) = match path.path() {
            "/ActivityDefinition/$apply" => ("ActivityDefinition", "activityDefinition"),
            "/PlanDefinition/$apply" => ("PlanDefinition", "planDefinition"),
            other => panic!("unexpected route {other}"),
        };
        let body: JsonValue = serde_json::from_str(body).unwrap();
        assert_eq!(
            body,
            json!({"resourceType":"Parameters","parameter":[
                {"name":name,"resource":{"resourceType":kind,"status":"active"}},
                {"name":"subject","valueString":"Patient/123"},
                {"name":"setting","valueCodeableConcept":{"text":"Example"}},
                {"name":"parameters","resource":{"resourceType":"Parameters","parameter":[{"name":"local","valueBoolean":true}]}}
            ]})
        );
        (200, json!({"resourceType":"CarePlan"}))
    });
    let provider = HttpServerProvider::new(base).unwrap();
    let params = json!({"resourceType":"Parameters","parameter":[
        {"name":"setting","valueCodeableConcept":{"text":"Example"}},
        {"name":"parameters","resource":{"resourceType":"Parameters","parameter":[{"name":"local","valueBoolean":true}]}}
    ]});
    for kind in ["PlanDefinition", "ActivityDefinition"] {
        let definition = json!({"resourceType":kind,"status":"active"});
        let reply = provider
            .apply(&definition, "Patient/123", &params)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply["resourceType"], "CarePlan");
    }
}

#[tokio::test]
async fn transform_uses_the_structure_map_route_and_the_correct_source_type() {
    let mut sources = [
        ("/r5/StructureMap/m1/$transform",None),
        ("/r5/StructureMap/$transform",Some(json!({"name":"source","valueUri":"http://example.org/StructureMap/local"}))),
        ("/r5/StructureMap/$transform",Some(json!({"name":"sourceMap","resource":{"resourceType":"StructureMap","status":"active"}})))
    ].into_iter();
    let base = serve_with_headers(sources.len(), move |line, body, _| {
        let (path, source) = sources.next().unwrap();
        let url = request_url(line);
        assert!(line.starts_with("POST "));
        assert_eq!(url.path(), path);
        assert_eq!(url.query(), Some("tenant=a"));
        let body: JsonValue = serde_json::from_str(body).unwrap();
        let mut expected = source.into_iter().collect::<Vec<_>>();
        expected.push(json!({"name":"content","resource":{"resourceType":"Patient","id":"123"}}));
        assert_eq!(
            body,
            json!({"resourceType":"Parameters","parameter":expected})
        );
        (200, json!({"resourceType":"Person","id":"123"}))
    });
    let provider = HttpServerProvider::new(format!("{base}/r5?tenant=a")).unwrap();
    for source in [
        json!({"resourceType":"StructureMap","id":"m1"}),
        json!("http://example.org/StructureMap/local"),
        json!({"resourceType":"StructureMap","status":"active"}),
    ] {
        let resource = json!({"resourceType":"Patient","id":"123"});
        let reply = provider
            .transform(&source, &resource)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply["resourceType"], "Person");
    }
}

#[tokio::test]
async fn apply_and_transform_reject_incomplete_inputs_locally() {
    let provider = HttpServerProvider::new("http://127.0.0.1:1".into()).unwrap();
    let patient = json!({"resourceType":"Patient"});
    let plan = json!({"resourceType":"PlanDefinition","id":"p1"});
    for (definition, subject, options) in [
        (&patient, "Patient/123", json!(null)),
        (&plan, "Patient/", json!(null)),
        (&plan, "/123", json!(null)),
        (&plan, "", json!(null)),
        (&plan, "Patient/123", json!("url=http://example.org/other")),
        (&plan, "Patient/123", json!("setting=invalid")),
    ] {
        assert!(matches!(
            provider.apply(definition, subject, &options).await,
            Err(crate::ModelError::ValidationError { .. })
        ));
    }
    for source in [json!(""), json!({"resourceType":"Patient"}), json!(null)] {
        assert!(matches!(
            provider.transform(&source, &patient).await,
            Err(crate::ModelError::ValidationError { .. })
        ));
    }
}
