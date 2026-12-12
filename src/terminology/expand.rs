//! ValueSet expansion with separate handling of unknown canonicals and
//! operational failures. A summary flattens one page of a hierarchical reply.

use super::{
    ExpandedValueSet, ExpansionParameter, ExpansionParameters, HttpTerminologyProvider,
    ValueSetConcept, ValueSetExpansion, split_canonical, terminology_error,
};
use crate::error::{ModelError, Result};
use serde_json::Value;

fn invalid(detail: &str) -> ModelError {
    ModelError::validation_error(format!("invalid $expand response: {detail}"))
}

pub(super) async fn by_canonical(
    provider: &HttpTerminologyProvider,
    canonical: &str,
    version: Option<&str>,
    count: Option<u32>,
    filters: Option<&ExpansionParameters>,
) -> Result<ExpandedValueSet> {
    let (url, embedded_version) = split_canonical(canonical);
    if let (Some(a), Some(b)) = (version, embedded_version)
        && a != b
    {
        return Err(ModelError::validation_error(
            "conflicting ValueSet versions",
        ));
    }
    let version = version.or(embedded_version);
    let count = count.map(|n| n.to_string());
    let mut query = vec![("url", url)];
    for (key, value) in [
        ("valueSetVersion", version),
        ("count", count.as_deref()),
        ("filter", filters.and_then(|p| p.filter.as_deref())),
        (
            "displayLanguage",
            filters.and_then(|p| p.language.as_deref()),
        ),
    ] {
        if let Some(value) = value {
            query.push((key, value));
        }
    }
    let response = provider.get_operation("ValueSet/$expand", &query).await?;
    read(response, true, Some(url), version).await
}

pub(super) async fn by_definition(
    provider: &HttpTerminologyProvider,
    value_set: &Value,
    count: Option<u32>,
) -> Result<ExpandedValueSet> {
    let mut parameter = vec![serde_json::json!({"name": "valueSet", "resource": value_set})];
    if let Some(count) = count {
        parameter.push(serde_json::json!({"name": "count", "valueInteger": count}));
    }
    let body = serde_json::json!({"resourceType": "Parameters", "parameter": parameter});
    let response = provider
        .build_request(
            reqwest::Method::POST,
            &format!("{}/ValueSet/$expand", provider.base_url),
        )
        .header("Content-Type", "application/fhir+json")
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            ModelError::validation_error(format!("$expand request failed: {}", e.without_url()))
        })?;
    read(
        response,
        false,
        value_set["url"].as_str(),
        value_set["version"].as_str(),
    )
    .await
}

async fn read(
    response: reqwest::Response,
    by_canonical: bool,
    url: Option<&str>,
    version: Option<&str>,
) -> Result<ExpandedValueSet> {
    let status = response.status();
    let mut body: Value = response.json().await.unwrap_or(Value::Null);
    // Only an unknown canonical permits callers to retry using a local
    // definition. A 5xx or a failed definition must not trigger that fallback.
    if by_canonical
        && (matches!(status.as_u16(), 404 | 410)
            || (matches!(status.as_u16(), 400 | 422)
                && body["resourceType"] == "OperationOutcome"
                && body["issue"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|issue| issue["code"] == "not-found")))
    {
        return Ok(ExpandedValueSet::Unknown);
    }
    if !status.is_success() || body["resourceType"] == "OperationOutcome" {
        return Err(terminology_error(status, &body));
    }
    if body["resourceType"] != "ValueSet" || !body["expansion"].is_object() {
        return Err(invalid("expected a ValueSet with an expansion"));
    }
    // Fill in missing provenance, but never label a different version as
    // the one requested.
    if let Some(url) = url {
        body["url"] = Value::String(url.to_owned());
    }
    if let Some(version) = version {
        match body.get("version") {
            None => body["version"] = Value::String(version.to_owned()),
            Some(actual) if actual != version => {
                return Err(invalid("unexpected ValueSet version"));
            }
            _ => {}
        }
    }
    Ok(ExpandedValueSet::Found(body))
}

fn optional_count(expansion: &Value, key: &str) -> Result<Option<u32>> {
    expansion
        .get(key)
        .map(|n| {
            n.as_u64()
                .and_then(|n| n.try_into().ok())
                .ok_or_else(|| invalid(&format!("expected an unsigned integer for {key}")))
        })
        .transpose()
}

fn children(node: &Value) -> Result<&[Value]> {
    match node.get("contains") {
        Some(Value::Array(items)) => Ok(items),
        None => Ok(&[]),
        _ => Err(invalid("contains must be an array")),
    }
}

/// Maintain one iterator per nesting level, including for very wide expansions.
/// Visiting a concept before its children preserves the order of each branch.
fn visit(expansion: &Value, mut concept: impl FnMut(&str, &Value)) -> Result<Option<u32>> {
    let total = optional_count(expansion, "total")?;
    optional_count(expansion, "offset")?;
    let mut pending = vec![children(expansion)?.iter()];
    while let Some(siblings) = pending.last_mut() {
        let Some(item) = siblings.next() else {
            pending.pop();
            continue;
        };
        if !item.is_object() {
            return Err(invalid("expected a concept object"));
        }
        if let Some(value) = item.get("code") {
            let code = value
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| invalid("invalid concept code"))?;
            concept(code, item);
        }
        let nested = children(item)?;
        if !nested.is_empty() {
            pending.push(nested.iter());
        }
    }
    Ok(total)
}

pub(super) fn checked(resource: ExpandedValueSet) -> Result<ExpandedValueSet> {
    if let ExpandedValueSet::Found(value_set) = &resource {
        visit(&value_set["expansion"], |_, _| {})?;
    }
    Ok(resource)
}

pub(super) fn summary(expansion: &Value) -> Result<ValueSetExpansion> {
    let mut contains = Vec::new();
    let total = visit(expansion, |code, item| {
        contains.push(ValueSetConcept {
            code: code.to_owned(),
            system: item["system"].as_str().map(String::from),
            display: item["display"].as_str().map(String::from),
        });
    })?;
    let parameters = expansion["parameter"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|parameter| {
            let name = parameter["name"].as_str()?.to_string();
            let value = parameter.as_object()?.iter().find_map(|(key, value)| {
                key.starts_with("value").then(|| match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
            })?;
            Some(ExpansionParameter { name, value })
        })
        .collect();
    Ok(ValueSetExpansion {
        total,
        contains,
        parameters,
        timestamp: expansion["timestamp"].as_str().map(String::from),
    })
}
