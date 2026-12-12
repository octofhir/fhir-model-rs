//! FHIR REST search transport shared by GET and POST.
use super::HttpServerProvider;
use crate::{ModelError, Result};
use serde_json::Value;

fn invalid(detail: &str) -> ModelError {
    ModelError::validation_error(format!("invalid search parameters: {detail}"))
}

fn scalar(value: &Value) -> Result<String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Bool(_) | Value::Number(_) => Ok(value.to_string()),
        _ => Err(invalid("expected a string, number or boolean")),
    }
}

/// Parse the JSON inputs used by the server functions. A vector preserves
/// repeated values and their order, including repeated keys in a URL string.
pub(super) fn query_pairs(input: &Value) -> Result<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    match input {
        Value::String(query) => {
            let query = query.strip_prefix('?').unwrap_or(query);
            pairs.extend(form_urlencoded::parse(query.as_bytes()).into_owned());
        }
        Value::Object(_) if input["resourceType"] == "Parameters" => {
            let Some(parameters) = input.get("parameter") else {
                return Ok(pairs);
            };
            let parameters = parameters
                .as_array()
                .ok_or_else(|| invalid("expected a parameter array"))?;
            for item in parameters {
                let name = item["name"]
                    .as_str()
                    .ok_or_else(|| invalid("missing parameter name"))?;
                let mut fields = item
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter(|(key, _)| key.starts_with("value") && key.len() > 5);
                let Some((_, value)) = fields.next() else {
                    return Err(invalid("expected a primitive value[x]"));
                };
                if fields.next().is_some()
                    || item.get("part").is_some()
                    || item.get("resource").is_some()
                {
                    return Err(invalid("expected exactly one value[x]"));
                }
                pairs.push((name.to_owned(), scalar(value)?));
            }
        }
        Value::Object(map) => {
            for (key, value) in map {
                if key == "resourceType" {
                    continue;
                }
                match value {
                    Value::Array(items) if items.is_empty() => {
                        return Err(invalid("empty filter array"));
                    }
                    Value::Array(items) => {
                        for item in items {
                            pairs.push((key.clone(), scalar(item)?));
                        }
                    }
                    other => pairs.push((key.clone(), scalar(other)?)),
                }
            }
        }
        _ => return Err(invalid("expected a query string, Parameters or an object")),
    }
    if pairs.iter().any(|(name, _)| name.trim().is_empty()) {
        return Err(invalid("empty parameter name"));
    }
    Ok(pairs)
}

impl HttpServerProvider {
    pub(super) async fn search_request(&self, post: bool, input: &Value) -> Result<Option<Value>> {
        let target = match input.get("resourceType") {
            None => None,
            Some(Value::String(name)) if name == "Parameters" => None,
            Some(Value::String(name))
                if !name.is_empty() && name.bytes().all(|ch| ch.is_ascii_alphanumeric()) =>
            {
                Some(name.as_str())
            }
            _ => return Err(invalid("invalid resource type")),
        };
        let filters = query_pairs(input)?;
        let mut path = Vec::new();
        if let Some(resource_type) = target {
            path.push(resource_type);
        }
        if post {
            // POST /[type] is the create interaction. Searches always carry
            // the _search suffix and a form body, even without filters.
            path.push("_search");
        }
        let mut url = self.operation_url(&path)?;
        let request = if post {
            let body = form_urlencoded::Serializer::new(String::new())
                .extend_pairs(&filters)
                .finish();
            self.client
                .post(url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(body)
        } else {
            if !filters.is_empty() {
                url.query_pairs_mut().extend_pairs(&filters);
            }
            self.client.get(url)
        };
        let response = request
            .header("Accept", "application/fhir+json")
            .send()
            .await
            .map_err(|e| {
                ModelError::schema_load_error(format!("Server search failed: {}", e.without_url()))
            })?;
        let status = response.status();
        if matches!(status.as_u16(), 404 | 410) {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(ModelError::schema_load_error(format!(
                "FHIR search returned {status}"
            )));
        }
        let body: Value = response.json().await.map_err(|e| {
            ModelError::schema_load_error(format!(
                "invalid FHIR search response: {}",
                e.without_url()
            ))
        })?;
        if body["resourceType"] != "Bundle" {
            return Err(ModelError::schema_load_error(
                "expected a Bundle from FHIR search",
            ));
        }
        Ok(Some(body))
    }
}
