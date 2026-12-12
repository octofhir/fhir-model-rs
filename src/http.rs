//! Shared transport settings for REST and terminology requests.
use crate::{ModelError, Result};
use reqwest::{Client, Url};

pub(crate) fn default_client() -> Result<Client> {
    Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .gzip(true)
        .build()
        .map_err(|error| {
            ModelError::schema_load_error(format!("Failed to create HTTP client: {error}"))
        })
}

/// Retain the complete request URL privately. Only the public base belongs in
/// provenance or a FHIRPath server variable, and only the origin in Debug.
pub(crate) struct Endpoint {
    base: Url,
    public: String,
}

impl Endpoint {
    pub(crate) fn parse(input: &str) -> Result<Self> {
        let invalid = || {
            ModelError::invalid_configuration(
                "expected an absolute HTTP(S) server URL without a fragment",
            )
        };
        let mut base = Url::parse(input).map_err(|_| invalid())?;
        if !matches!(base.scheme(), "http" | "https") || base.fragment().is_some() {
            return Err(invalid());
        }
        let path = base.path().trim_end_matches('/').to_owned();
        base.set_path(&path);
        let public = format!("{}{path}", base.origin().ascii_serialization());
        Ok(Self { base, public })
    }

    pub(crate) fn public(&self) -> &str {
        &self.public
    }

    pub(crate) fn origin(&self) -> String {
        self.base.origin().ascii_serialization()
    }

    /// Append each segment before the original query, preserving gateway
    /// filters and preventing embedded delimiters from changing the route.
    pub(crate) fn url<'a>(&self, path: impl IntoIterator<Item = &'a str>) -> Result<Url> {
        let mut url = self.base.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| ModelError::invalid_configuration("invalid server path"))?;
            segments.pop_if_empty();
            for part in path {
                // URL normalization would silently discard a dot segment.
                if matches!(part, "" | "." | "..") {
                    return Err(ModelError::validation_error(
                        "invalid operation path segment",
                    ));
                }
                segments.push(part);
            }
        }
        Ok(url)
    }
}
