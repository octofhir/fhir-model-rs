//! HTTP support for [ConceptMap/$translate](https://hl7.org/fhir/R4/conceptmap-operation-translate.html).

use super::{EquivalenceLevel, HttpTerminologyProvider, TranslationResult, TranslationTarget};
use crate::error::{ModelError, Result};
use serde_json::Value;

pub(super) async fn request(
    provider: &HttpTerminologyProvider,
    code: &str,
    system: &str,
    concept_map: Option<&str>,
) -> Result<TranslationResult> {
    if code.trim().is_empty() || system.trim().is_empty() {
        return Err(ModelError::validation_error(
            "$translate requires a source code and its system",
        ));
    }
    let mut params = vec![("code", code), ("system", system)];
    if let Some(canonical) = concept_map {
        if let Some((url, version)) = canonical.split_once('|') {
            params.extend([("url", url), ("conceptMapVersion", version)]);
        } else {
            params.push(("url", canonical));
        }
    }
    let endpoint = reqwest::Url::parse_with_params(
        &format!("{}/ConceptMap/$translate", provider.base_url),
        params,
    )
    .map_err(|e| ModelError::invalid_configuration(format!("terminology server URL: {e}")))?;
    let response = provider
        .build_request(reqwest::Method::GET, endpoint.as_str())
        .send()
        .await
        .map_err(|e| {
            ModelError::validation_error(format!("$translate request failed: {}", e.without_url()))
        })?;
    let status = response.status();
    let body: Value = response.json().await.map_err(|e| {
        ModelError::validation_error(format!(
            "invalid $translate response ({status}): {}",
            e.without_url()
        ))
    })?;
    if !status.is_success() || body["resourceType"] == "OperationOutcome" {
        return Err(super::terminology_error(status, &body));
    }
    parse(&body)
}

fn invalid(reason: &str) -> ModelError {
    ModelError::validation_error(format!("invalid $translate response: {reason}"))
}

/// Parameters and their parts are unordered. Only `match` may repeat among
/// the fields read here.
fn single<'a>(items: &'a [Value], names: &[&str]) -> Result<Option<&'a Value>> {
    let mut matches = items.iter().filter(|item| {
        item["name"]
            .as_str()
            .is_some_and(|name| names.contains(&name))
    });
    let first = matches.next();
    if matches.next().is_some() {
        return Err(invalid(&format!("duplicate {}", names[0])));
    }
    Ok(first)
}

fn parse(body: &Value) -> Result<TranslationResult> {
    if body["resourceType"] != "Parameters" {
        return Err(invalid("expected Parameters"));
    }
    let params = body["parameter"]
        .as_array()
        .ok_or_else(|| invalid("missing parameter"))?;
    let success = single(params, &["result"])?
        .and_then(|p| p["valueBoolean"].as_bool())
        .ok_or_else(|| invalid("expected a boolean result"))?;
    let message = single(params, &["message"])?
        .map(|p| {
            p["valueString"]
                .as_str()
                .map(String::from)
                .ok_or_else(|| invalid("expected a string message"))
        })
        .transpose()?;
    let mut targets = Vec::new();
    if success {
        for item in params.iter().filter(|p| p["name"] == "match") {
            if let Some(target) = target(item)? {
                targets.push(target);
            }
        }
        if targets.is_empty() {
            return Err(invalid("result is true without a mapped concept"));
        }
    }
    Ok(TranslationResult {
        success,
        targets,
        message,
    })
}

fn target(item: &Value) -> Result<Option<TranslationTarget>> {
    let parts = item["part"]
        .as_array()
        .ok_or_else(|| invalid("missing match parts"))?;
    // R4 describes the target relative to the source. Our enum and R5
    // relationship codes describe the source relative to the target.
    let relation = single(parts, &["equivalence", "relationship"])?
        .map(|p| {
            p["valueCode"]
                .as_str()
                .ok_or_else(|| invalid("missing relationship code"))
        })
        .transpose()?;
    let equivalence = match relation {
        Some("equivalent" | "equal") => EquivalenceLevel::Equivalent,
        Some("wider" | "subsumes" | "source-is-narrower-than-target") => EquivalenceLevel::Narrower,
        Some("narrower" | "specializes" | "source-is-broader-than-target") => {
            EquivalenceLevel::Broader
        }
        Some("relatedto" | "inexact" | "related-to") | None => EquivalenceLevel::Related,
        Some("unmatched" | "disjoint" | "not-related-to") => return Ok(None),
        _ => return Err(invalid("unknown match relationship")),
    };
    let concept = single(parts, &["concept"])?.ok_or_else(|| invalid("missing match concept"))?;
    let coding = &concept["valueCoding"];
    let required = |name: &str| {
        coding[name]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(String::from)
            .ok_or_else(|| invalid(&format!("missing match.concept.{name}")))
    };
    Ok(Some(TranslationTarget {
        code: required("code")?,
        system: required("system")?,
        display: coding["display"].as_str().map(String::from),
        equivalence,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn incomplete_source_is_rejected_before_building_a_request() {
        let provider = HttpTerminologyProvider::new("invalid URL".into()).unwrap();
        for (code, system) in [("", "http://source"), ("a", " ")] {
            let error = request(&provider, code, system, None).await.unwrap_err();
            assert!(error.to_string().contains("source code and its system"));
        }
    }

    #[test]
    fn r4_equivalence_and_r5_relationship_keep_the_source_direction() {
        let mapping = |name, code| {
            target(&json!({"part":[
                {"name":name, "valueCode":code},
                {"name":"concept","valueCoding":{"system":"http://target","code":"x"}}
            ]}))
            .unwrap()
            .map(|t| t.equivalence)
        };
        for (name, broader, narrower, negative) in [
            ("equivalence", "specializes", "subsumes", "disjoint"),
            (
                "relationship",
                "source-is-broader-than-target",
                "source-is-narrower-than-target",
                "not-related-to",
            ),
        ] {
            assert!(matches!(
                mapping(name, broader),
                Some(EquivalenceLevel::Broader)
            ));
            assert!(matches!(
                mapping(name, narrower),
                Some(EquivalenceLevel::Narrower)
            ));
            assert!(mapping(name, negative).is_none());
        }
    }

    #[test]
    fn reject_ambiguous_results_and_incomplete_codings() {
        let result = json!({"name":"result","valueBoolean":true});
        let concept = json!({"name":"concept","valueCoding":{"system":"http://target","code":"x"}});
        let positive = json!({"name":"match","part":[concept]});
        for params in [
            json!([positive]),
            json!([result, result, positive]),
            json!([result,{"name":"match","part":[concept,concept]}]),
            json!([result,{"name":"match","part":[concept,{"name":"relationship","valueCode":"unknown"}]}]),
            json!([result,{"name":"match","part":[{"name":"concept","valueCoding":{"code":"x"}}]}]),
            json!([result,{"name":"match","part":[{"name":"concept","valueCoding":{"system":"http://target","code":""}}]}]),
        ] {
            assert!(
                parse(&json!({"resourceType":"Parameters","parameter":params})).is_err(),
                "{params}"
            );
        }
        let mapping =
            parse(&json!({"resourceType":"Parameters","parameter":[result,positive]})).unwrap();
        assert!(matches!(
            mapping.targets[0].equivalence,
            EquivalenceLevel::Related
        ));
    }
}
