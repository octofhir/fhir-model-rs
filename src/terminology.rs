//! Simple terminology service abstractions for FHIR validation

use async_trait::async_trait;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::error::Result;

#[cfg(feature = "caching")]
mod cache_keys;
#[cfg(feature = "caching")]
use cache_keys::{LookupRef, ValidationRef};
#[cfg(feature = "http-client")]
mod expand;
#[cfg(feature = "http-client")]
mod lookup;
#[cfg(feature = "http-client")]
mod parameters;
#[cfg(feature = "http-client")]
mod translate;

/// Simple terminology service provider
#[async_trait]
pub trait TerminologyProvider: Send + Sync + std::fmt::Debug {
    /// Validate a code against a code system. An explicit negative result is
    /// `Ok(false)`. HTTP and protocol failures return an error.
    async fn validate_code(&self, code: &str, system: &str, version: Option<&str>) -> Result<bool>;

    /// Expand one page of a ValueSet. The HTTP provider visits each returned
    /// concept before its children. Use [Self::expand_valueset_resource] for
    /// paging metadata and the original hierarchy.
    async fn expand_valueset(
        &self,
        valueset_url: &str,
        parameters: Option<&ExpansionParameters>,
    ) -> Result<ValueSetExpansion>;

    /// Translate a code from its source system using a ConceptMap.
    ///
    /// The HTTP provider accepts a canonical URL with an optional `|version`.
    /// A valid response without a match has `success == false`. Transport
    /// errors, OperationOutcomes and malformed replies return an error.
    async fn translate_code(
        &self,
        source_code: &str,
        source_system: &str,
        concept_map_url: Option<&str>,
    ) -> Result<TranslationResult>;

    /// Look up concept details from a code system
    async fn lookup_code(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
        properties: Option<Vec<&str>>,
    ) -> Result<LookupResult>;

    /// Validate a code against a value set
    async fn validate_code_vs(
        &self,
        valueset: &str,
        system: Option<&str>,
        code: &str,
        display: Option<&str>,
    ) -> Result<ValidationResult>;

    /// Test subsumption relationships between concepts. The HTTP provider
    /// requires a recognized outcome, including an explicit `not-subsumed`.
    async fn subsumes(&self, system: &str, parent: &str, child: &str) -> Result<SubsumptionResult>;

    /// Test connection to a terminology server. The HTTP provider checks
    /// for a CapabilityStatement from the metadata endpoint.
    async fn test_connection(&self) -> Result<ConnectionStatus>;

    /// The base URL of the terminology server behind this provider, if any:
    /// identifies it in provenance and messages.
    fn endpoint(&self) -> Option<&str> {
        None
    }

    /// `ValueSet/$expand` of the value set `url` (and `version`), returned
    /// as the server sent it: the whole ValueSet resource, with its
    /// expansion's `total`, `offset`, `parameter`, nested `contains`,
    /// `version`, `inactive`, `abstract` and extensions, so a caller can
    /// tell a complete membership from a page. `count` asks for that many
    /// members. A server that does not know the value set is
    /// [`ExpandedValueSet::Unknown`]; any other failure is an error, never an
    /// empty expansion.
    ///
    /// Providers that cannot expand this way keep the default, an error.
    async fn expand_valueset_resource(
        &self,
        url: &str,
        version: Option<&str>,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        let _ = (version, count);
        Err(crate::error::ModelError::generic(format!(
            "this terminology provider cannot expand {url}"
        )))
    }

    /// `ValueSet/$expand` of a ValueSet definition (`valueSet` parameter),
    /// for a value set the server cannot know by canonical; the definition
    /// is sent to the server. As [`Self::expand_valueset_resource`]
    /// otherwise.
    async fn expand_valueset_definition(
        &self,
        value_set: &serde_json::Value,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        let _ = (value_set, count);
        Err(crate::error::ModelError::generic(
            "this terminology provider cannot expand a ValueSet definition",
        ))
    }
}

/// A terminology server's answer to a strict `ValueSet/$expand`.
#[derive(Debug, Clone)]
pub enum ExpandedValueSet {
    /// The expanded ValueSet resource, as the server returned it.
    Found(serde_json::Value),
    /// The server does not know the value set.
    Unknown,
}

/// Expansion parameters for ValueSet operations
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ExpansionParameters {
    /// Filter string
    pub filter: Option<String>,
    /// Maximum number of codes to return
    pub count: Option<u32>,
    /// Language preferences
    pub language: Option<String>,
}

/// Result of ValueSet expansion
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ValueSetExpansion {
    /// The expanded codes
    pub contains: Vec<ValueSetConcept>,
    /// Total count of concepts
    pub total: Option<u32>,
    /// Expansion parameters used
    pub parameters: Vec<ExpansionParameter>,
    /// Expansion timestamp
    pub timestamp: Option<String>,
}

/// A concept in a ValueSet expansion
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ValueSetConcept {
    /// The code
    pub code: String,
    /// The system
    pub system: Option<String>,
    /// Display text
    pub display: Option<String>,
}

/// Expansion parameter
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ExpansionParameter {
    /// Parameter name
    pub name: String,
    /// Parameter value
    pub value: String,
}

/// Result of code translation
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct TranslationResult {
    /// Whether translation was successful
    pub success: bool,
    /// Translation targets
    pub targets: Vec<TranslationTarget>,
    /// Explanation of a failure or a warning about successful matches
    pub message: Option<String>,
}

/// Translation target
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct TranslationTarget {
    /// Target code
    pub code: String,
    /// Target system
    pub system: String,
    /// Display text
    pub display: Option<String>,
    /// Equivalence level
    pub equivalence: EquivalenceLevel,
}

/// Equivalence level for translations
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum EquivalenceLevel {
    /// Equivalent concepts
    Equivalent,
    /// Related concepts
    Related,
    /// Source is narrower than target
    Narrower,
    /// Source is broader than target
    Broader,
}

/// Connection status for terminology server
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ConnectionStatus {
    /// Whether connection succeeded
    pub connected: bool,
    /// Response time in milliseconds
    pub response_time_ms: Option<u64>,
    /// Software version from CapabilityStatement.software.version when available
    pub server_version: Option<String>,
    /// Error message if connection failed
    pub error: Option<String>,
}

/// Result of concept lookup operation
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct LookupResult {
    /// The concept display name
    pub display: Option<String>,
    /// The concept definition
    pub definition: Option<String>,
    /// Top-level properties with a value. Nested groups are not flattened.
    pub properties: Vec<ConceptProperty>,
}

/// A concept property from lookup
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ConceptProperty {
    /// Property code
    pub code: String,
    /// Primitive text, or a JSON object string for a FHIR `Coding`.
    pub value: String,
    /// FHIR type such as `decimal`, `dateTime` or `Coding`.
    pub property_type: Option<String>,
}

/// Result of validation operation
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ValidationResult {
    /// Whether validation succeeded
    pub result: bool,
    /// Display text for the code
    pub display: Option<String>,
    /// Validation message
    pub message: Option<String>,
}

/// Result of subsumption test
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SubsumptionResult {
    /// Subsumption outcome
    pub outcome: SubsumptionOutcome,
}

/// Subsumption outcomes
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum SubsumptionOutcome {
    /// Parent subsumes child
    Subsumes,
    /// Child subsumes parent
    SubsumedBy,
    /// Concepts are equivalent
    Equivalent,
    /// No subsumption relationship
    NotSubsumed,
}

/// No-operation terminology provider for testing
#[derive(Debug, Clone, Default)]
pub struct NoOpTerminologyProvider;

#[async_trait]
impl TerminologyProvider for NoOpTerminologyProvider {
    async fn validate_code(
        &self,
        _code: &str,
        _system: &str,
        _version: Option<&str>,
    ) -> Result<bool> {
        Ok(true)
    }

    async fn expand_valueset(
        &self,
        _valueset_url: &str,
        _parameters: Option<&ExpansionParameters>,
    ) -> Result<ValueSetExpansion> {
        Ok(ValueSetExpansion {
            contains: Vec::new(),
            total: Some(0),
            parameters: Vec::new(),
            timestamp: None,
        })
    }

    async fn translate_code(
        &self,
        source_code: &str,
        source_system: &str,
        _concept_map_url: Option<&str>,
    ) -> Result<TranslationResult> {
        Ok(TranslationResult {
            success: true,
            targets: vec![TranslationTarget {
                code: source_code.to_string(),
                system: source_system.to_string(),
                display: None,
                equivalence: EquivalenceLevel::Equivalent,
            }],
            message: None,
        })
    }

    async fn lookup_code(
        &self,
        _system: &str,
        code: &str,
        _version: Option<&str>,
        _properties: Option<Vec<&str>>,
    ) -> Result<LookupResult> {
        Ok(LookupResult {
            display: Some(format!("Mock display for {code}")),
            definition: Some(format!("Mock definition for {code}")),
            properties: Vec::new(),
        })
    }

    async fn validate_code_vs(
        &self,
        _valueset: &str,
        _system: Option<&str>,
        _code: &str,
        _display: Option<&str>,
    ) -> Result<ValidationResult> {
        Ok(ValidationResult {
            result: true,
            display: Some("Mock display".to_string()),
            message: None,
        })
    }

    async fn subsumes(
        &self,
        _system: &str,
        _parent: &str,
        _child: &str,
    ) -> Result<SubsumptionResult> {
        Ok(SubsumptionResult {
            outcome: SubsumptionOutcome::NotSubsumed,
        })
    }

    async fn test_connection(&self) -> Result<ConnectionStatus> {
        Ok(ConnectionStatus {
            connected: true,
            response_time_ms: Some(0),
            server_version: Some("NoOp-1.0.0".to_string()),
            error: None,
        })
    }
}

/// HTTP-based TerminologyProvider implementation.
///
/// `translate_code` issues an R4 `ConceptMap/$translate` request. The second
/// argument is the system of the input code. Matches include their own target
/// systems. Both R4 equivalence and R5 relationship codes are understood.
///
/// ```no_run
/// use octofhir_fhir_model::{HttpTerminologyProvider, Result, TerminologyProvider};
///
/// # async fn example() -> Result<()> {
/// let provider = HttpTerminologyProvider::new("https://tx.example.org/fhir".into())?;
/// let translation = provider.translate_code(
///     "home",
///     "http://hl7.org/fhir/address-use",
///     Some("http://hl7.org/fhir/ConceptMap/cm-address-use-v2"),
/// ).await?;
/// for target in translation.targets {
///     println!("{} | {} ({:?})", target.system, target.code, target.equivalence);
/// }
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "http-client")]
pub struct HttpTerminologyProvider {
    /// HTTP client for making requests
    client: reqwest::Client,
    /// Includes any static query parameters needed by a gateway.
    base_url: reqwest::Url,
    /// Base endpoint without user info or query, suitable for provenance.
    endpoint: String,
    /// Authentication token (if needed)
    auth_token: Option<String>,
}

#[cfg(feature = "http-client")]
impl std::fmt::Debug for HttpTerminologyProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Neither a bearer token nor a URL's user info or query belongs in a log.
        let origin = self.base_url.origin().ascii_serialization();
        f.debug_struct("HttpTerminologyProvider")
            .field("origin", &origin)
            .field("authenticated", &self.auth_token.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "http-client")]
fn split_canonical(canonical: &str) -> (&str, Option<&str>) {
    match canonical.split_once('|') {
        Some((url, version)) => (url, Some(version)),
        None => (canonical, None),
    }
}

#[cfg(feature = "http-client")]
impl HttpTerminologyProvider {
    /// Create a provider with a 30-second timeout. The absolute HTTP(S)
    /// endpoint may include a path prefix and static query parameters.
    pub fn new(base_url: String) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .gzip(true)
            .build()
            .map_err(|e| {
                crate::error::ModelError::schema_load_error(format!(
                    "Failed to create HTTP client: {e}"
                ))
            })?;

        Self::with_client(base_url, client)
    }

    /// Reuse an application's HTTP connection pool and client settings,
    /// including its timeout, proxy and TLS configuration.
    ///
    /// ```no_run
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// use octofhir_fhir_model::terminology::HttpTerminologyProvider;
    ///
    /// let http = reqwest::Client::builder()
    ///     .timeout(std::time::Duration::from_secs(5))
    ///     .build()?;
    /// let provider = HttpTerminologyProvider::with_client(
    ///     "https://example.org/fhir".to_owned(),
    ///     http.clone(),
    /// )?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_client(base_url: String, client: reqwest::Client) -> Result<Self> {
        let invalid = || {
            crate::error::ModelError::invalid_configuration(
                "expected an absolute HTTP(S) terminology server URL without a fragment",
            )
        };
        let mut base_url = reqwest::Url::parse(&base_url).map_err(|_| invalid())?;
        if !matches!(base_url.scheme(), "http" | "https") || base_url.fragment().is_some() {
            return Err(invalid());
        }
        let path = base_url.path().trim_end_matches('/').to_owned();
        base_url.set_path(&path);
        let endpoint = format!("{}{path}", base_url.origin().ascii_serialization());
        Ok(Self {
            client,
            base_url,
            endpoint,
            auth_token: None,
        })
    }

    /// Set authentication token
    pub fn with_auth_token(mut self, token: String) -> Self {
        self.auth_token = Some(token);
        self
    }

    /// Append operation path segments before any static gateway parameters.
    fn build_request(
        &self,
        method: reqwest::Method,
        operation: &str,
        query: &[(&str, &str)],
    ) -> Result<reqwest::RequestBuilder> {
        let mut url = self.base_url.clone();
        url.path_segments_mut()
            .map_err(|_| crate::error::ModelError::invalid_configuration("invalid server path"))?
            .pop_if_empty()
            .extend(operation.split('/'));
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query.iter().copied());
        }
        let mut request = self.client.request(method, url);

        if let Some(token) = &self.auth_token {
            request = request.bearer_auth(token);
        }

        Ok(request.header("Accept", "application/fhir+json"))
    }
}

#[cfg(feature = "http-client")]
fn terminology_error(
    status: reqwest::StatusCode,
    body: &serde_json::Value,
) -> crate::error::ModelError {
    let issue = &body["issue"][0];
    let detail = issue["details"]["text"]
        .as_str()
        .or_else(|| issue["diagnostics"].as_str())
        .map(|text| format!(": {text}"))
        .unwrap_or_default();
    crate::error::ModelError::validation_error(format!(
        "the terminology server answered {status}{detail}"
    ))
}

#[cfg(feature = "http-client")]
#[async_trait]
impl TerminologyProvider for HttpTerminologyProvider {
    async fn validate_code(&self, code: &str, system: &str, version: Option<&str>) -> Result<bool> {
        // CodeSystem/$validate-code identifies the CodeSystem by `url`.
        let mut query = vec![("url", system), ("code", code)];
        if let Some(version) = version {
            query.push(("version", version));
        }
        self.get_parameters("CodeSystem/$validate-code", &query)
            .await?
            .boolean_result()
    }

    async fn expand_valueset(
        &self,
        valueset_url: &str,
        parameters: Option<&ExpansionParameters>,
    ) -> Result<ValueSetExpansion> {
        let count = parameters.and_then(|p| p.count);
        match expand::by_canonical(self, valueset_url, None, count, parameters).await? {
            ExpandedValueSet::Found(resource) => expand::summary(&resource["expansion"]),
            ExpandedValueSet::Unknown => Err(crate::error::ModelError::validation_error(format!(
                "ValueSet {valueset_url} is not known to {}",
                self.endpoint
            ))),
        }
    }

    async fn translate_code(
        &self,
        source_code: &str,
        source_system: &str,
        concept_map_url: Option<&str>,
    ) -> Result<TranslationResult> {
        translate::request(self, source_code, source_system, concept_map_url).await
    }

    async fn lookup_code(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
        properties: Option<Vec<&str>>,
    ) -> Result<LookupResult> {
        let mut query = vec![("system", system), ("code", code)];
        if let Some(version) = version {
            query.push(("version", version));
        }
        if let Some(properties) = properties {
            query.extend(
                properties
                    .into_iter()
                    .map(|property| ("property", property)),
            );
        }
        let params = self.get_parameters("CodeSystem/$lookup", &query).await?;
        lookup::parse(&params)
    }

    async fn validate_code_vs(
        &self,
        valueset: &str,
        system: Option<&str>,
        code: &str,
        display: Option<&str>,
    ) -> Result<ValidationResult> {
        let (url, version) = split_canonical(valueset);
        let mut query = vec![("url", url), ("code", code)];
        if let Some(version) = version {
            query.push(("valueSetVersion", version));
        }
        // A primitive code may rely on the ValueSet to identify its system.
        query.push(match system {
            Some(system) => ("system", system),
            None => ("inferSystem", "true"),
        });
        if let Some(display) = display {
            query.push(("display", display));
        }
        let params = self
            .get_parameters("ValueSet/$validate-code", &query)
            .await?;
        Ok(ValidationResult {
            result: params.boolean_result()?,
            display: params.string("display")?,
            message: params.string("message")?,
        })
    }

    async fn subsumes(&self, system: &str, parent: &str, child: &str) -> Result<SubsumptionResult> {
        let query = [("system", system), ("codeA", parent), ("codeB", child)];
        let params = self.get_parameters("CodeSystem/$subsumes", &query).await?;
        let outcome = match params.outcome()? {
            "subsumes" => SubsumptionOutcome::Subsumes,
            "subsumed-by" => SubsumptionOutcome::SubsumedBy,
            "equivalent" => SubsumptionOutcome::Equivalent,
            "not-subsumed" => SubsumptionOutcome::NotSubsumed,
            _ => {
                return Err(crate::error::ModelError::validation_error(
                    "unrecognized $subsumes outcome",
                ));
            }
        };
        Ok(SubsumptionResult { outcome })
    }

    fn endpoint(&self) -> Option<&str> {
        Some(&self.endpoint)
    }

    async fn expand_valueset_resource(
        &self,
        url: &str,
        version: Option<&str>,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        expand::checked(expand::by_canonical(self, url, version, count, None).await?)
    }

    async fn expand_valueset_definition(
        &self,
        value_set: &serde_json::Value,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        expand::checked(expand::by_definition(self, value_set, count).await?)
    }

    async fn test_connection(&self) -> Result<ConnectionStatus> {
        let start = std::time::Instant::now();

        let response = match self
            .build_request(reqwest::Method::GET, "metadata", &[])?
            .send()
            .await
        {
            Ok(response) => response,
            Err(e) => {
                return Ok(ConnectionStatus {
                    connected: false,
                    response_time_ms: None,
                    server_version: None,
                    error: Some(format!("Connection failed: {}", e.without_url())),
                });
            }
        };
        let status = response.status();
        let body = response
            .json::<serde_json::Value>()
            .await
            .unwrap_or_default();
        let error = if !status.is_success() || body["resourceType"] == "OperationOutcome" {
            Some(terminology_error(status, &body).to_string())
        } else if body["resourceType"] != "CapabilityStatement" {
            Some("expected a CapabilityStatement from /metadata".to_owned())
        } else {
            None
        };
        let server_version = if error.is_none() {
            body["software"]["version"].as_str().map(String::from)
        } else {
            None
        };
        Ok(ConnectionStatus {
            connected: error.is_none(),
            response_time_ms: Some(start.elapsed().as_millis() as u64),
            server_version,
            error,
        })
    }
}

// ============================================================================
// Caching Infrastructure
// ============================================================================

use std::time::Duration;

/// Cache configuration for terminology operations
///
/// Controls TTL and maximum size for each type of cached operation.
/// Default values are optimized for typical FHIR terminology usage patterns.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct TerminologyCacheConfig {
    /// TTL for validation cache entries (default: 1 hour)
    pub validation_ttl: Duration,
    /// Maximum entries in validation cache (default: 10,000)
    pub validation_max_size: u64,
    /// TTL for expansion cache entries (default: 1 hour)
    pub expansion_ttl: Duration,
    /// Maximum entries in expansion cache (default: 1,000)
    pub expansion_max_size: u64,
    /// TTL for lookup cache entries (default: 24 hours)
    pub lookup_ttl: Duration,
    /// Maximum entries in lookup cache (default: 5,000)
    pub lookup_max_size: u64,
}

impl Default for TerminologyCacheConfig {
    fn default() -> Self {
        Self {
            validation_ttl: Duration::from_secs(3600), // 1 hour
            validation_max_size: 10_000,
            expansion_ttl: Duration::from_secs(3600), // 1 hour
            expansion_max_size: 1_000,
            lookup_ttl: Duration::from_secs(86400), // 24 hours
            lookup_max_size: 5_000,
        }
    }
}

impl TerminologyCacheConfig {
    /// Create a new cache configuration with custom TTLs
    pub fn new(validation_ttl: Duration, expansion_ttl: Duration, lookup_ttl: Duration) -> Self {
        Self {
            validation_ttl,
            expansion_ttl,
            lookup_ttl,
            ..Default::default()
        }
    }

    /// Set validation cache TTL
    pub fn with_validation_ttl(mut self, ttl: Duration) -> Self {
        self.validation_ttl = ttl;
        self
    }

    /// Set validation cache max size
    pub fn with_validation_max_size(mut self, size: u64) -> Self {
        self.validation_max_size = size;
        self
    }

    /// Set expansion cache TTL
    pub fn with_expansion_ttl(mut self, ttl: Duration) -> Self {
        self.expansion_ttl = ttl;
        self
    }

    /// Set expansion cache max size
    pub fn with_expansion_max_size(mut self, size: u64) -> Self {
        self.expansion_max_size = size;
        self
    }

    /// Set lookup cache TTL
    pub fn with_lookup_ttl(mut self, ttl: Duration) -> Self {
        self.lookup_ttl = ttl;
        self
    }

    /// Set lookup cache max size
    pub fn with_lookup_max_size(mut self, size: u64) -> Self {
        self.lookup_max_size = size;
        self
    }
}

/// Cache statistics for terminology provider
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct TerminologyCacheStats {
    /// Number of entries in the validation cache
    pub validation_entries: u64,
    /// Number of entries in the expansion cache
    pub expansion_entries: u64,
    /// Number of entries in the lookup cache
    pub lookup_entries: u64,
}

// ============================================================================
// Cache Key Types (for caching feature)
// ============================================================================

/// Key for validation cache
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
#[cfg(feature = "caching")]
pub struct ValidationCacheKey {
    /// Value set URL for validate_code_vs, or system for validate_code
    pub key: String,
    /// System (optional for validate_code_vs)
    pub system: Option<String>,
    /// Code being validated
    pub code: String,
    /// Version (optional)
    pub version: Option<String>,
}

// A code can be valid in a CodeSystem while a ValueSet with the same
// canonical excludes it. Include the operation without changing the public
// ValidationCacheKey fields or splitting the configured capacity.
#[cfg(feature = "caching")]
#[derive(Debug, Clone, PartialEq, Eq)]
enum ValidationQuery {
    CodeSystem(ValidationCacheKey),
    ValueSet(ValidationCacheKey),
}

/// Key for lookup cache
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(feature = "caching")]
pub struct LookupCacheKey {
    /// Code system URL
    pub system: String,
    /// Code
    pub code: String,
    /// Version (optional)
    pub version: Option<String>,
}

// ============================================================================
// CachedTerminologyProvider (requires "caching" feature)
// ============================================================================

#[cfg(feature = "caching")]
use moka::future::Cache;
#[cfg(feature = "caching")]
use std::sync::Arc;

/// Cached wrapper around any TerminologyProvider
///
/// Concurrent identical requests share one provider call for code validation,
/// ValueSet validation without display checks, unfiltered lookups and unfiltered
/// expansion summaries. Successful answers, including explicit negative
/// validations, are cached until expiry or eviction. Errors are never cached.
/// Other requests go directly to the wrapped provider.
///
/// # Example
///
/// ```no_run
/// use octofhir_fhir_model::{CachedTerminologyProvider, Result, TerminologyProvider};
///
/// # async fn check(inner: impl TerminologyProvider + 'static) -> Result<()> {
/// let cached = CachedTerminologyProvider::with_default_config(inner);
/// cached.validate_code("home", "http://hl7.org/fhir/address-use", None).await?;
/// cached.sync().await;
/// assert_eq!(cached.cache_stats().validation_entries, 1);
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "caching")]
pub struct CachedTerminologyProvider<T: TerminologyProvider> {
    inner: T,
    validation_cache: Cache<ValidationQuery, ValidationResult>,
    expansion_cache: Cache<String, Arc<ValueSetExpansion>>,
    lookup_cache: Cache<LookupCacheKey, Arc<LookupResult>>,
    #[allow(dead_code)]
    config: TerminologyCacheConfig,
}

#[cfg(feature = "caching")]
impl<T: TerminologyProvider> std::fmt::Debug for CachedTerminologyProvider<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedTerminologyProvider")
            .field("inner", &self.inner)
            .field("validation_entries", &self.validation_cache.entry_count())
            .field("expansion_entries", &self.expansion_cache.entry_count())
            .field("lookup_entries", &self.lookup_cache.entry_count())
            .finish()
    }
}

#[cfg(feature = "caching")]
impl<T: TerminologyProvider> CachedTerminologyProvider<T> {
    /// Create a new cached provider with custom configuration
    pub fn new(inner: T, config: TerminologyCacheConfig) -> Self {
        let validation_cache = Cache::builder()
            .max_capacity(config.validation_max_size)
            .time_to_live(config.validation_ttl)
            .build();

        let expansion_cache = Cache::builder()
            .max_capacity(config.expansion_max_size)
            .time_to_live(config.expansion_ttl)
            .build();

        let lookup_cache = Cache::builder()
            .max_capacity(config.lookup_max_size)
            .time_to_live(config.lookup_ttl)
            .build();

        Self {
            inner,
            validation_cache,
            expansion_cache,
            lookup_cache,
            config,
        }
    }

    /// Create a new cached provider with default configuration
    pub fn with_default_config(inner: T) -> Self {
        Self::new(inner, TerminologyCacheConfig::default())
    }

    /// Read an unfiltered expansion summary by canonical without copying
    /// the vector of concepts on every cache hit. Clones of the returned
    /// `Arc` remain valid after expiry, eviction or [Self::clear_cache].
    pub async fn expand_valueset_shared(&self, canonical: &str) -> Result<Arc<ValueSetExpansion>> {
        self.expansion_cache
            .try_get_with_by_ref(canonical, async {
                self.inner
                    .expand_valueset(canonical, None)
                    .await
                    .map(Arc::new)
            })
            .await
            .map_err(crate::error::ModelError::from_shared)
    }

    /// Read a complete code lookup without cloning its definition or properties.
    /// The system, code and optional version identify the cached response.
    /// Use [TerminologyProvider::lookup_code] for filtered properties.
    pub async fn lookup_code_shared(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
    ) -> Result<Arc<LookupResult>> {
        let key = LookupRef(system, code, version);
        if let Some(hit) = self.lookup_cache.get(&key).await {
            return Ok(hit);
        }
        // Keep the larger in-flight request out of the hot path's future.
        Box::pin(self.lookup_cache.try_get_with(key.into(), async {
            self.inner
                .lookup_code(system, code, version, None)
                .await
                .map(Arc::new)
        }))
        .await
        .map_err(crate::error::ModelError::from_shared)
    }

    async fn cached_validation(&self, key: ValidationRef<'_>) -> Result<ValidationResult> {
        if let Some(hit) = self.validation_cache.get(&key).await {
            return Ok(hit);
        }
        let request = async {
            match key {
                ValidationRef::CodeSystem {
                    system,
                    code,
                    version,
                } => Ok(ValidationResult {
                    result: self.inner.validate_code(code, system, version).await?,
                    display: None,
                    message: None,
                }),
                ValidationRef::ValueSet {
                    canonical,
                    system,
                    code,
                } => {
                    self.inner
                        .validate_code_vs(canonical, system, code, None)
                        .await
                }
            }
        };
        Box::pin(self.validation_cache.try_get_with(key.into(), request))
            .await
            .map_err(crate::error::ModelError::from_shared)
    }

    /// Get cache statistics
    pub fn cache_stats(&self) -> TerminologyCacheStats {
        TerminologyCacheStats {
            validation_entries: self.validation_cache.entry_count(),
            expansion_entries: self.expansion_cache.entry_count(),
            lookup_entries: self.lookup_cache.entry_count(),
        }
    }

    /// Clear all caches
    pub fn clear_cache(&self) {
        self.validation_cache.invalidate_all();
        self.expansion_cache.invalidate_all();
        self.lookup_cache.invalidate_all();
    }

    /// Sync pending cache operations (moka is eventually consistent)
    pub async fn sync(&self) {
        self.validation_cache.run_pending_tasks().await;
        self.expansion_cache.run_pending_tasks().await;
        self.lookup_cache.run_pending_tasks().await;
    }

    /// Get reference to the inner provider
    pub fn inner(&self) -> &T {
        &self.inner
    }
}

#[cfg(feature = "caching")]
#[async_trait]
impl<T: TerminologyProvider + 'static> TerminologyProvider for CachedTerminologyProvider<T> {
    async fn validate_code(&self, code: &str, system: &str, version: Option<&str>) -> Result<bool> {
        self.cached_validation(ValidationRef::CodeSystem {
            system,
            code,
            version,
        })
        .await
        .map(|answer| answer.result)
    }

    async fn expand_valueset(
        &self,
        valueset_url: &str,
        parameters: Option<&ExpansionParameters>,
    ) -> Result<ValueSetExpansion> {
        // Only cache expansions without parameters
        if parameters.is_some() {
            return self.inner.expand_valueset(valueset_url, parameters).await;
        }

        self.expand_valueset_shared(valueset_url)
            .await
            .map(Arc::unwrap_or_clone)
    }

    async fn translate_code(
        &self,
        source_code: &str,
        source_system: &str,
        concept_map_url: Option<&str>,
    ) -> Result<TranslationResult> {
        // Translation is not cached (typically less frequent, context-dependent)
        self.inner
            .translate_code(source_code, source_system, concept_map_url)
            .await
    }

    async fn lookup_code(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
        properties: Option<Vec<&str>>,
    ) -> Result<LookupResult> {
        // Only cache lookups without property filters
        if properties.is_some() {
            return self
                .inner
                .lookup_code(system, code, version, properties)
                .await;
        }

        self.lookup_code_shared(system, code, version)
            .await
            .map(Arc::unwrap_or_clone)
    }

    async fn validate_code_vs(
        &self,
        valueset: &str,
        system: Option<&str>,
        code: &str,
        display: Option<&str>,
    ) -> Result<ValidationResult> {
        // Only cache validations without display (display matching is extra validation)
        if display.is_some() {
            return self
                .inner
                .validate_code_vs(valueset, system, code, display)
                .await;
        }

        self.cached_validation(ValidationRef::ValueSet {
            canonical: valueset,
            system,
            code,
        })
        .await
    }

    async fn subsumes(&self, system: &str, parent: &str, child: &str) -> Result<SubsumptionResult> {
        // Subsumption is not cached (complex hierarchical lookups)
        self.inner.subsumes(system, parent, child).await
    }

    fn endpoint(&self) -> Option<&str> {
        self.inner.endpoint()
    }

    async fn expand_valueset_resource(
        &self,
        url: &str,
        version: Option<&str>,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        // Not cached: a caller asking for the whole membership resolves it
        // once and records what it got.
        self.inner
            .expand_valueset_resource(url, version, count)
            .await
    }

    async fn expand_valueset_definition(
        &self,
        value_set: &serde_json::Value,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        self.inner
            .expand_valueset_definition(value_set, count)
            .await
    }

    async fn test_connection(&self) -> Result<ConnectionStatus> {
        // Connection test is never cached
        self.inner.test_connection().await
    }
}

// ============================================================================
// DefaultTerminologyProvider (requires "http-client" + "caching" features)
// ============================================================================

/// Default ready-to-use terminology provider with HTTP client and caching
///
/// This is the recommended way to use terminology services for most applications.
/// It combines the HTTP terminology provider with automatic caching.
///
/// # Features Required
///
/// This type requires both `http-client` and `caching` features to be enabled.
///
/// # Example
///
/// ```no_run
/// use octofhir_fhir_model::{DefaultTerminologyProvider, Result, TerminologyProvider};
///
/// # async fn check(server: &str, token: String) -> Result<bool> {
/// let provider = DefaultTerminologyProvider::with_server(server)?.with_auth(token);
/// provider.validate_code("home", "http://hl7.org/fhir/address-use", None).await
/// # }
/// ```
#[cfg(all(feature = "http-client", feature = "caching"))]
pub struct DefaultTerminologyProvider {
    inner: CachedTerminologyProvider<HttpTerminologyProvider>,
}

#[cfg(all(feature = "http-client", feature = "caching"))]
impl std::fmt::Debug for DefaultTerminologyProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DefaultTerminologyProvider")
            .field("inner", &self.inner)
            .finish()
    }
}

#[cfg(all(feature = "http-client", feature = "caching"))]
impl DefaultTerminologyProvider {
    /// Default terminology server URL (tx.fhir.org R4)
    pub const DEFAULT_SERVER_URL: &'static str = "https://tx.fhir.org/r4";

    /// Create with default tx.fhir.org endpoint and default cache config
    pub fn new() -> Result<Self> {
        Self::with_server(Self::DEFAULT_SERVER_URL)
    }

    /// Create with custom server URL and default cache config
    pub fn with_server(base_url: &str) -> Result<Self> {
        Self::with_config(base_url, TerminologyCacheConfig::default())
    }

    /// Create with custom server URL and cache configuration
    pub fn with_config(base_url: &str, cache_config: TerminologyCacheConfig) -> Result<Self> {
        let http_provider = HttpTerminologyProvider::new(base_url.to_string())?;
        let cached = CachedTerminologyProvider::new(http_provider, cache_config);
        Ok(Self { inner: cached })
    }

    /// Set or replace the bearer token. The HTTP connection pool and cache
    /// settings are retained. Cached results belong to the previous identity
    /// and are discarded even if the token is set after the first request.
    #[must_use]
    pub fn with_auth(self, token: String) -> Self {
        let CachedTerminologyProvider { inner, config, .. } = self.inner;
        Self {
            inner: CachedTerminologyProvider::new(inner.with_auth_token(token), config),
        }
    }

    /// Create with custom server URL, cache configuration, and authentication
    pub fn with_config_and_auth(
        base_url: &str,
        cache_config: TerminologyCacheConfig,
        auth_token: String,
    ) -> Result<Self> {
        let http_provider =
            HttpTerminologyProvider::new(base_url.to_string())?.with_auth_token(auth_token);
        let cached = CachedTerminologyProvider::new(http_provider, cache_config);
        Ok(Self { inner: cached })
    }

    /// Read an unfiltered expansion summary without copying its concepts.
    /// See [CachedTerminologyProvider::expand_valueset_shared].
    pub async fn expand_valueset_shared(&self, canonical: &str) -> Result<Arc<ValueSetExpansion>> {
        self.inner.expand_valueset_shared(canonical).await
    }

    /// Share an unfiltered code lookup across callers.
    /// See [CachedTerminologyProvider::lookup_code_shared].
    pub async fn lookup_code_shared(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
    ) -> Result<Arc<LookupResult>> {
        self.inner.lookup_code_shared(system, code, version).await
    }

    /// Get cache statistics
    pub fn cache_stats(&self) -> TerminologyCacheStats {
        self.inner.cache_stats()
    }

    /// Clear all caches
    pub fn clear_cache(&self) {
        self.inner.clear_cache();
    }

    /// Sync pending cache operations
    pub async fn sync(&self) {
        self.inner.sync().await;
    }
}

#[cfg(all(feature = "http-client", feature = "caching"))]
#[async_trait]
impl TerminologyProvider for DefaultTerminologyProvider {
    async fn validate_code(&self, code: &str, system: &str, version: Option<&str>) -> Result<bool> {
        self.inner.validate_code(code, system, version).await
    }

    async fn expand_valueset(
        &self,
        valueset_url: &str,
        parameters: Option<&ExpansionParameters>,
    ) -> Result<ValueSetExpansion> {
        self.inner.expand_valueset(valueset_url, parameters).await
    }

    async fn translate_code(
        &self,
        source_code: &str,
        source_system: &str,
        concept_map_url: Option<&str>,
    ) -> Result<TranslationResult> {
        self.inner
            .translate_code(source_code, source_system, concept_map_url)
            .await
    }

    async fn lookup_code(
        &self,
        system: &str,
        code: &str,
        version: Option<&str>,
        properties: Option<Vec<&str>>,
    ) -> Result<LookupResult> {
        self.inner
            .lookup_code(system, code, version, properties)
            .await
    }

    async fn validate_code_vs(
        &self,
        valueset: &str,
        system: Option<&str>,
        code: &str,
        display: Option<&str>,
    ) -> Result<ValidationResult> {
        self.inner
            .validate_code_vs(valueset, system, code, display)
            .await
    }

    async fn subsumes(&self, system: &str, parent: &str, child: &str) -> Result<SubsumptionResult> {
        self.inner.subsumes(system, parent, child).await
    }

    fn endpoint(&self) -> Option<&str> {
        self.inner.endpoint()
    }

    async fn expand_valueset_resource(
        &self,
        url: &str,
        version: Option<&str>,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        // Not cached: a caller asking for the whole membership resolves it
        // once and records what it got.
        self.inner
            .expand_valueset_resource(url, version, count)
            .await
    }

    async fn expand_valueset_definition(
        &self,
        value_set: &serde_json::Value,
        count: Option<u32>,
    ) -> Result<ExpandedValueSet> {
        self.inner
            .expand_valueset_definition(value_set, count)
            .await
    }

    async fn test_connection(&self) -> Result<ConnectionStatus> {
        self.inner.test_connection().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_noop_terminology_provider() {
        let provider = NoOpTerminologyProvider;

        // Test basic operations
        assert!(
            provider
                .validate_code("test", "http://test.com", None)
                .await
                .unwrap()
        );

        let expansion = provider
            .expand_valueset("http://test.com/vs", None)
            .await
            .unwrap();
        assert_eq!(expansion.total, Some(0));
        assert!(expansion.contains.is_empty());
    }

    #[test]
    fn test_cache_config_default() {
        let config = TerminologyCacheConfig::default();
        assert_eq!(config.validation_ttl, Duration::from_secs(3600));
        assert_eq!(config.validation_max_size, 10_000);
        assert_eq!(config.expansion_ttl, Duration::from_secs(3600));
        assert_eq!(config.expansion_max_size, 1_000);
        assert_eq!(config.lookup_ttl, Duration::from_secs(86400));
        assert_eq!(config.lookup_max_size, 5_000);
    }

    #[test]
    fn test_cache_config_builder() {
        let config = TerminologyCacheConfig::default()
            .with_validation_ttl(Duration::from_secs(1800))
            .with_validation_max_size(5_000)
            .with_expansion_ttl(Duration::from_secs(7200))
            .with_expansion_max_size(500);

        assert_eq!(config.validation_ttl, Duration::from_secs(1800));
        assert_eq!(config.validation_max_size, 5_000);
        assert_eq!(config.expansion_ttl, Duration::from_secs(7200));
        assert_eq!(config.expansion_max_size, 500);
    }

    #[test]
    fn test_cache_stats_default() {
        let stats = TerminologyCacheStats::default();
        assert_eq!(stats.validation_entries, 0);
        assert_eq!(stats.expansion_entries, 0);
        assert_eq!(stats.lookup_entries, 0);
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn test_cached_provider_basic() {
        let inner = NoOpTerminologyProvider;
        let cached = CachedTerminologyProvider::with_default_config(inner);

        // Initial stats should be zero
        let stats = cached.cache_stats();
        assert_eq!(stats.validation_entries, 0);
        assert_eq!(stats.expansion_entries, 0);
        assert_eq!(stats.lookup_entries, 0);

        // Validate a code
        let result = cached
            .validate_code("test", "http://test.com", None)
            .await
            .unwrap();
        assert!(result);

        // Sync cache tasks
        cached.sync().await;

        // Stats should now show one validation entry
        let stats = cached.cache_stats();
        assert_eq!(stats.validation_entries, 1);
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn test_cached_provider_expansion() {
        let inner = NoOpTerminologyProvider;
        let cached = CachedTerminologyProvider::with_default_config(inner);

        // Expand a valueset
        let expansion = cached
            .expand_valueset("http://test.com/vs", None)
            .await
            .unwrap();
        assert!(expansion.contains.is_empty());

        // Sync cache tasks
        cached.sync().await;

        // Stats should show expansion cached
        let stats = cached.cache_stats();
        assert_eq!(stats.expansion_entries, 1);

        // Expand again - should hit cache
        let expansion2 = cached
            .expand_valueset("http://test.com/vs", None)
            .await
            .unwrap();
        assert!(expansion2.contains.is_empty());
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn expansion_snapshots_survive_eviction_and_refresh() {
        let cached = CachedTerminologyProvider::with_default_config(NoOpTerminologyProvider);
        let first = cached.expand_valueset_shared("urn:v|1").await.unwrap();
        let reused = cached.expand_valueset_shared("urn:v|1").await.unwrap();
        assert!(Arc::ptr_eq(&first, &reused));
        let other = cached.expand_valueset_shared("urn:v|2").await.unwrap();
        assert!(!Arc::ptr_eq(&first, &other));
        cached.clear_cache();
        let fresh = cached.expand_valueset_shared("urn:v|1").await.unwrap();
        assert!(!Arc::ptr_eq(&first, &fresh));
        assert_eq!(first.total, Some(0));
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn shared_lookups_are_scoped_to_the_code_system_code_and_version() {
        let cached = CachedTerminologyProvider::with_default_config(NoOpTerminologyProvider);
        let first = cached
            .lookup_code_shared("urn:a", "code", Some("1"))
            .await
            .unwrap();
        let same = cached
            .lookup_code_shared("urn:a", "code", Some("1"))
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&first, &same));
        for (system, code, version) in [
            ("urn:b", "code", Some("1")),
            ("urn:a", "other", Some("1")),
            ("urn:a", "code", Some("2")),
            ("urn:a", "code", None),
        ] {
            let other = cached
                .lookup_code_shared(system, code, version)
                .await
                .unwrap();
            assert!(!Arc::ptr_eq(&first, &other));
        }
        cached.clear_cache();
        let fresh = cached
            .lookup_code_shared("urn:a", "code", Some("1"))
            .await
            .unwrap();
        assert!(!Arc::ptr_eq(&first, &fresh));
        assert!(first.definition.is_some());
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn test_cached_provider_clear_cache() {
        let inner = NoOpTerminologyProvider;
        let cached = CachedTerminologyProvider::with_default_config(inner);

        // Add some entries
        cached
            .validate_code("test", "http://test.com", None)
            .await
            .unwrap();
        cached
            .expand_valueset("http://test.com/vs", None)
            .await
            .unwrap();
        cached
            .lookup_code("http://test.com", "test", None, None)
            .await
            .unwrap();

        // Sync cache tasks
        cached.sync().await;

        // Verify entries were added
        let stats = cached.cache_stats();
        assert!(stats.validation_entries > 0);
        assert!(stats.expansion_entries > 0);
        assert!(stats.lookup_entries > 0);

        // Clear cache
        cached.clear_cache();
        cached.sync().await;

        // Verify cache is cleared
        let stats = cached.cache_stats();
        assert_eq!(stats.validation_entries, 0);
        assert_eq!(stats.expansion_entries, 0);
        assert_eq!(stats.lookup_entries, 0);
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn test_cached_provider_validate_code_vs() {
        let inner = NoOpTerminologyProvider;
        let cached = CachedTerminologyProvider::with_default_config(inner);

        // Validate code against valueset
        let result = cached
            .validate_code_vs("http://test.com/vs", Some("http://system"), "test", None)
            .await
            .unwrap();
        assert!(result.result);

        // Sync cache tasks
        cached.sync().await;

        // Should be cached
        let stats = cached.cache_stats();
        assert_eq!(stats.validation_entries, 1);

        // Call again - should hit cache
        let result2 = cached
            .validate_code_vs("http://test.com/vs", Some("http://system"), "test", None)
            .await
            .unwrap();
        assert!(result2.result);
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn validation_cache_distinguishes_the_operation_when_canonicals_match() {
        let provider = CachedTerminologyProvider::with_default_config(NoOpTerminologyProvider);
        let canonical = "urn:example";
        provider.validate_code("a", canonical, None).await.unwrap();
        let membership = provider
            .validate_code_vs(canonical, None, "a", None)
            .await
            .unwrap();
        assert_eq!(membership.display.as_deref(), Some("Mock display"));
        provider.sync().await;
        assert_eq!(provider.cache_stats().validation_entries, 2);
    }

    #[cfg(feature = "caching")]
    #[tokio::test]
    async fn test_cached_provider_inner_access() {
        let inner = NoOpTerminologyProvider;
        let cached = CachedTerminologyProvider::with_default_config(inner);

        // Access inner provider
        let inner_ref = cached.inner();
        assert!(
            inner_ref
                .validate_code("test", "http://test.com", None)
                .await
                .unwrap()
        );
    }
}

#[cfg(all(test, feature = "http-client"))]
mod http_tests;
