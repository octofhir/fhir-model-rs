//! FHIR Server API abstractions for FHIRPath %server variable
//!
//! This module defines the `ServerProvider` trait that enables FHIRPath expressions
//! to interact with FHIR servers for CRUD operations, search, and server operations.

use async_trait::async_trait;
use serde_json::Value as JsonValue;
use std::sync::Arc;

use crate::error::Result;

#[cfg(all(test, feature = "http-client"))]
mod http_tests;
#[cfg(feature = "http-client")]
mod search;

/// Server provider trait for FHIR RESTful API operations
///
/// Implementations of this trait provide access to FHIR server operations
/// that can be invoked from FHIRPath expressions via the `%server` variable.
///
/// All methods return `Result<Option<JsonValue>>` where:
/// - `Ok(Some(value))` = successful operation with result
/// - `Ok(None)` = operation completed but no result (e.g., not found, failed)
/// - `Err(e)` = operation could not be attempted (connectivity, configuration errors)
#[async_trait]
pub trait ServerProvider: Send + Sync + std::fmt::Debug {
    /// Read a resource by type and id
    ///
    /// Corresponds to `GET [base]/[type]/[id]`
    async fn read(&self, resource_type: &str, id: &str) -> Result<Option<JsonValue>>;

    /// Create a new resource
    ///
    /// Corresponds to `POST [base]/[type]`
    /// The resource id, if present, will be ignored by the server.
    async fn create(&self, resource: &JsonValue) -> Result<Option<JsonValue>>;

    /// Update an existing resource
    ///
    /// Corresponds to `PUT [base]/[type]/[id]`
    /// The resource must have an id.
    async fn update(&self, resource: &JsonValue) -> Result<Option<JsonValue>>;

    /// Delete a resource
    ///
    /// Corresponds to `DELETE [base]/[type]/[id]`
    /// Returns true if successfully deleted, false otherwise.
    async fn delete(&self, resource: &JsonValue) -> Result<bool>;

    /// Search by URL-encoded query string, FHIR Parameters resource with
    /// primitive values or a flat JSON object. An object with a resource type
    /// such as `Patient` selects a type search. A Parameters resource is a
    /// list of filters for system search. Use `_type` to filter by type.
    ///
    /// GET puts the filters in the URL. POST submits them as form data to
    /// `[base]/_search` or `[base]/[type]/_search`. Repeated keys and arrays
    /// produce multiple values for the same filter. The HTTP provider returns
    /// an empty Bundle unchanged, `None` for 404/410 and an error for other
    /// HTTP failures, connectivity problems and invalid replies.
    async fn search(&self, do_post: bool, parameters: &JsonValue) -> Result<Option<JsonValue>>;

    /// Apply a FHIR Patch operation
    ///
    /// - `parameters`: Parameters resource describing the patch
    ///
    /// Corresponds to `PATCH [base]/[type]/[id]`
    async fn patch(&self, parameters: &JsonValue) -> Result<Option<JsonValue>>;

    /// Get server capabilities
    ///
    /// - `mode`: optional mode string for the capabilities operation
    ///
    /// Corresponds to `GET [base]/metadata`
    async fn capabilities(&self, mode: Option<&str>) -> Result<Option<JsonValue>>;

    /// Validate a resource
    ///
    /// - `resource`: the resource to validate
    /// - `mode`: validation mode
    /// - `parameters`: additional parameters
    ///
    /// Corresponds to `POST [base]/[type]/$validate`
    async fn validate(
        &self,
        resource: &JsonValue,
        mode: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>>;

    /// Transform a resource using a StructureMap
    ///
    /// - `source`: the StructureMap to use
    /// - `content`: the resource/content to transform
    ///
    /// Corresponds to `POST [base]/$transform`
    async fn transform(&self, source: &JsonValue, content: &JsonValue)
    -> Result<Option<JsonValue>>;

    /// Retrieve all related resources ($everything)
    ///
    /// - `resource_type`: resource type
    /// - `id`: resource id
    /// - `parameters`: a URL-encoded string, FHIR Parameters with primitive
    ///   values, a flat JSON object or JSON null to omit filters
    ///
    /// Corresponds to `GET [base]/[type]/[id]/$everything`
    async fn everything(
        &self,
        resource_type: &str,
        id: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>>;

    /// Apply a PlanDefinition or ActivityDefinition
    ///
    /// - `resource`: the definition resource
    /// - `subject`: subject reference (type/id)
    /// - `parameters`: additional parameters
    ///
    /// Corresponds to `POST [base]/[type]/[id]/$apply`
    async fn apply(
        &self,
        resource: &JsonValue,
        subject: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>>;

    /// Get the base URL of this server
    fn base_url(&self) -> &str;

    /// Create a new provider instance pointing at a different base URL.
    /// Used by %server.at(url) to create providers for different endpoints.
    /// Default returns None (provider does not support URL switching).
    fn with_base_url(&self, _url: &str) -> Option<Arc<dyn ServerProvider>> {
        None
    }
}

/// No-op server provider that returns empty/error for all operations
///
/// Used as a default when no server is configured.
#[derive(Debug, Default, Clone)]
pub struct NoOpServerProvider;

#[async_trait]
impl ServerProvider for NoOpServerProvider {
    async fn read(&self, _resource_type: &str, _id: &str) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn create(&self, _resource: &JsonValue) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn update(&self, _resource: &JsonValue) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn delete(&self, _resource: &JsonValue) -> Result<bool> {
        Ok(false)
    }

    async fn search(&self, _do_post: bool, _parameters: &JsonValue) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn patch(&self, _parameters: &JsonValue) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn capabilities(&self, _mode: Option<&str>) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn validate(
        &self,
        _resource: &JsonValue,
        _mode: &str,
        _parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn transform(
        &self,
        _source: &JsonValue,
        _content: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn everything(
        &self,
        _resource_type: &str,
        _id: &str,
        _parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    async fn apply(
        &self,
        _resource: &JsonValue,
        _subject: &str,
        _parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        Ok(None)
    }

    fn base_url(&self) -> &str {
        ""
    }
}

/// HTTP-based FHIR server provider.
///
/// The configured URL may include a path prefix and fixed gateway query
/// parameters. [`ServerProvider::base_url`] returns the public origin and path
/// without credentials or query. Requires the `http-client` feature.
#[cfg(feature = "http-client")]
pub struct HttpServerProvider {
    client: reqwest::Client,
    endpoint: crate::http::Endpoint,
}

#[cfg(feature = "http-client")]
impl std::fmt::Debug for HttpServerProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpServerProvider")
            .field("origin", &self.endpoint.origin())
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "http-client")]
impl HttpServerProvider {
    /// Create a provider for an absolute HTTP(S) base with a 30-second timeout.
    pub fn new(base_url: String) -> Result<Self> {
        Self::with_client(base_url, crate::http::default_client()?)
    }

    /// Reuse an application connection pool, headers and timeout.
    /// Switching servers via [`ServerProvider::with_base_url`] creates a
    /// default client so private headers stay scoped to the original server.
    pub fn with_client(base_url: String, client: reqwest::Client) -> Result<Self> {
        Ok(Self {
            client,
            endpoint: crate::http::Endpoint::parse(&base_url)?,
        })
    }

    fn extract_type_and_id(resource: &JsonValue) -> Option<(&str, &str)> {
        Some((
            resource.get("resourceType")?.as_str()?,
            resource.get("id")?.as_str()?,
        ))
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        operation: &str,
    ) -> Result<reqwest::Response> {
        request
            .header("Accept", "application/fhir+json")
            .send()
            .await
            .map_err(|error| {
                crate::ModelError::schema_load_error(format!(
                    "Server {operation} failed: {}",
                    error.without_url()
                ))
            })
    }

    async fn execute(
        &self,
        request: reqwest::RequestBuilder,
        operation: &str,
    ) -> Result<Option<JsonValue>> {
        let response = self.send(request, operation).await?;
        if !response.status().is_success() {
            return Ok(None);
        }
        let body = response.bytes().await.map_err(|error| {
            crate::ModelError::schema_load_error(format!(
                "Failed to read server response: {}",
                error.without_url()
            ))
        })?;
        // A successful create or update can omit the returned representation.
        if body.is_empty() {
            return Ok(None);
        }
        serde_json::from_slice(&body).map(Some).map_err(|error| {
            crate::ModelError::schema_load_error(format!(
                "Failed to parse server response: {error}"
            ))
        })
    }

    async fn write(
        &self,
        request: reqwest::RequestBuilder,
        operation: &str,
        body: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        self.execute(
            request
                .header("Content-Type", "application/fhir+json")
                .json(body),
            operation,
        )
        .await
    }
}

#[cfg(feature = "http-client")]
#[async_trait]
impl ServerProvider for HttpServerProvider {
    async fn read(&self, resource_type: &str, id: &str) -> Result<Option<JsonValue>> {
        let url = self.endpoint.url([resource_type, id])?;
        self.execute(self.client.get(url), "read").await
    }

    async fn create(&self, resource: &JsonValue) -> Result<Option<JsonValue>> {
        let resource_type = resource
            .get("resourceType")
            .and_then(|rt| rt.as_str())
            .unwrap_or("Resource");
        let url = self.endpoint.url([resource_type])?;
        self.write(self.client.post(url), "create", resource).await
    }

    async fn update(&self, resource: &JsonValue) -> Result<Option<JsonValue>> {
        let (resource_type, id) = Self::extract_type_and_id(resource).ok_or_else(|| {
            crate::error::ModelError::schema_load_error(
                "Resource must have resourceType and id for update".to_string(),
            )
        })?;
        let url = self.endpoint.url([resource_type, id])?;
        self.write(self.client.put(url), "update", resource).await
    }

    async fn delete(&self, resource: &JsonValue) -> Result<bool> {
        let (resource_type, id) = Self::extract_type_and_id(resource).ok_or_else(|| {
            crate::error::ModelError::schema_load_error(
                "Resource must have resourceType and id for delete".to_string(),
            )
        })?;
        let url = self.endpoint.url([resource_type, id])?;
        let response = self.send(self.client.delete(url), "delete").await?;
        Ok(response.status().is_success())
    }

    async fn search(&self, do_post: bool, parameters: &JsonValue) -> Result<Option<JsonValue>> {
        self.search_request(do_post, parameters).await
    }

    async fn patch(&self, parameters: &JsonValue) -> Result<Option<JsonValue>> {
        // Extract target resource info from parameters
        let resource_type = parameters
            .get("resourceType")
            .and_then(|rt| rt.as_str())
            .unwrap_or("Resource");
        let id = parameters
            .get("id")
            .and_then(|id| id.as_str())
            .unwrap_or("");
        let url = self.endpoint.url([resource_type, id])?;

        self.write(self.client.patch(url), "patch", parameters)
            .await
    }

    async fn capabilities(&self, mode: Option<&str>) -> Result<Option<JsonValue>> {
        let mut url = self.endpoint.url(["metadata"])?;
        if let Some(mode) = mode {
            url.query_pairs_mut().append_pair("mode", mode);
        }
        self.execute(self.client.get(url), "capabilities").await
    }

    async fn validate(
        &self,
        resource: &JsonValue,
        mode: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        let resource_type = resource
            .get("resourceType")
            .and_then(|rt| rt.as_str())
            .unwrap_or("Resource");
        let mut url = self.endpoint.url([resource_type, "$validate"])?;
        url.query_pairs_mut().append_pair("mode", mode);

        // Build Parameters resource with the resource to validate
        let params = serde_json::json!({
            "resourceType": "Parameters",
            "parameter": [
                {"name": "resource", "resource": resource},
                {"name": "mode", "valueCode": mode}
            ]
        });

        let _ = parameters; // Additional parameters could be merged in future

        self.write(self.client.post(url), "validate", &params).await
    }

    async fn transform(
        &self,
        source: &JsonValue,
        content: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        let url = self.endpoint.url(["$transform"])?;
        let params = serde_json::json!({
            "resourceType": "Parameters",
            "parameter": [
                {"name": "source", "resource": source},
                {"name": "content", "resource": content}
            ]
        });

        self.write(self.client.post(url), "transform", &params)
            .await
    }

    async fn everything(
        &self,
        resource_type: &str,
        id: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        let mut url = self.endpoint.url([resource_type, id, "$everything"])?;
        if !parameters.is_null() {
            let filters = search::query_pairs(parameters)?;
            if !filters.is_empty() {
                url.query_pairs_mut().extend_pairs(filters);
            }
        }

        self.execute(self.client.get(url), "everything").await
    }

    async fn apply(
        &self,
        resource: &JsonValue,
        subject: &str,
        parameters: &JsonValue,
    ) -> Result<Option<JsonValue>> {
        let resource_type = resource
            .get("resourceType")
            .and_then(|rt| rt.as_str())
            .unwrap_or("PlanDefinition");
        let id = resource.get("id").and_then(|id| id.as_str()).unwrap_or("");
        let url = self.endpoint.url([resource_type, id, "$apply"])?;

        let params = serde_json::json!({
            "resourceType": "Parameters",
            "parameter": [
                {"name": "subject", "valueString": subject}
            ]
        });

        let _ = parameters; // Additional parameters could be merged in future

        self.write(self.client.post(url), "apply", &params).await
    }

    fn base_url(&self) -> &str {
        self.endpoint.public()
    }

    fn with_base_url(&self, url: &str) -> Option<Arc<dyn ServerProvider>> {
        HttpServerProvider::new(url.to_string())
            .ok()
            .map(|p| Arc::new(p) as Arc<dyn ServerProvider>)
    }
}
