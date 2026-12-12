//! Shared transport for terminology operations returning a FHIR Parameters resource.

use super::HttpTerminologyProvider;
use crate::error::{ModelError, Result};
use serde_json::Value;

impl HttpTerminologyProvider {
    pub(super) async fn get_operation(
        &self,
        operation: &str,
        query: &[(&str, &str)],
    ) -> Result<reqwest::Response> {
        let endpoint =
            reqwest::Url::parse_with_params(&format!("{}/{operation}", self.base_url), query)
                .map_err(|e| {
                    ModelError::invalid_configuration(format!("terminology server URL: {e}"))
                })?;
        self.build_request(reqwest::Method::GET, endpoint.as_str())
            .send()
            .await
            .map_err(|e| {
                ModelError::validation_error(format!(
                    "{operation} request failed: {}",
                    e.without_url()
                ))
            })
    }

    pub(super) async fn get_parameters(
        &self,
        operation: &'static str,
        query: &[(&str, &str)],
    ) -> Result<Parameters> {
        let response = self.get_operation(operation, query).await?;
        let status = response.status();
        let body: Value = response.json().await.map_err(|e| {
            ModelError::validation_error(format!(
                "invalid {operation} response ({status}): {}",
                e.without_url()
            ))
        })?;
        if !status.is_success() || body["resourceType"] == "OperationOutcome" {
            return Err(super::terminology_error(status, &body));
        }
        Parameters::parse(operation, body)
    }
}

/// A typed view of the output fields we consume. A failed operation must
/// never become a negative result that could be stored in a validation cache.
pub(super) struct Parameters {
    operation: &'static str,
    items: Vec<Value>,
}

impl Parameters {
    pub(super) fn parse(operation: &'static str, mut body: Value) -> Result<Self> {
        if body["resourceType"] == "Parameters"
            && let Some(Value::Array(items)) = body.get_mut("parameter").map(Value::take)
        {
            return Ok(Self { operation, items });
        }
        Err(ModelError::validation_error(format!(
            "{operation} expected a Parameters resource with a parameter array"
        )))
    }

    pub(super) fn repeated<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Value> {
        self.items.iter().filter(move |item| item["name"] == name)
    }

    pub(super) fn boolean_result(&self) -> Result<bool> {
        single(&self.items, &["result"])?
            .and_then(|p| p["valueBoolean"].as_bool())
            .ok_or_else(|| {
                ModelError::validation_error(format!(
                    "{} expected a boolean result",
                    self.operation
                ))
            })
    }

    pub(super) fn outcome(&self) -> Result<&str> {
        single(&self.items, &["outcome"])?
            .and_then(|p| p["valueCode"].as_str())
            .ok_or_else(|| {
                ModelError::validation_error(format!("{} expected an outcome code", self.operation))
            })
    }

    pub(super) fn string(&self, name: &str) -> Result<Option<String>> {
        single(&self.items, &[name])?
            .map(|p| {
                p["valueString"].as_str().map(String::from).ok_or_else(|| {
                    ModelError::validation_error(format!(
                        "{} expected a string for {name}",
                        self.operation
                    ))
                })
            })
            .transpose()
    }
}

/// Read a singleton parameter or part, including aliases across FHIR versions.
pub(super) fn single<'a>(items: &'a [Value], names: &[&str]) -> Result<Option<&'a Value>> {
    let mut matches = items.iter().filter(|item| {
        item["name"]
            .as_str()
            .is_some_and(|name| names.contains(&name))
    });
    let first = matches.next();
    if matches.next().is_some() {
        return Err(ModelError::validation_error(format!(
            "duplicate parameter {}",
            names[0]
        )));
    }
    Ok(first)
}
