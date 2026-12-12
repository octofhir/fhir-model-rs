//! Error types for FHIR model operations

/// Result type for FHIR model operations
pub type Result<T> = std::result::Result<T, ModelError>;

/// Error types for FHIR model operations
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    /// Type not found in model
    #[error("Type not found: {type_name}")]
    TypeNotFound {
        /// Name of the type that was not found
        type_name: String,
    },

    /// Property not found on type
    #[error("Property '{property}' not found on type '{type_name}'")]
    PropertyNotFound {
        /// Name of the type being accessed
        type_name: String,
        /// Name of the property that was not found
        property: String,
    },

    /// Schema loading error
    #[error("Schema loading error: {message}")]
    SchemaLoadError {
        /// Error message describing the schema loading failure
        message: String,
    },

    /// Validation error
    #[error("Validation error: {message}")]
    ValidationError {
        /// Error message describing the validation failure
        message: String,
    },

    /// Constraint evaluation error
    #[error("Constraint evaluation error: {constraint_key}: {message}")]
    ConstraintError {
        /// Key identifying the constraint that failed
        constraint_key: String,
        /// Error message describing the constraint failure
        message: String,
    },

    /// Reference resolution error
    #[error("Reference resolution error: {reference}: {message}")]
    ReferenceError {
        /// The reference that could not be resolved
        reference: String,
        /// Error message describing the resolution failure
        message: String,
    },

    /// Type incompatibility error
    #[error("Type incompatibility: expected {expected}, got {actual}")]
    TypeIncompatibility {
        /// The expected type
        expected: String,
        /// The actual type that was encountered
        actual: String,
    },

    /// Configuration error
    #[error("Invalid configuration: {message}")]
    InvalidConfiguration {
        /// Error message describing the configuration error
        message: String,
    },

    /// Network or I/O error
    #[error("I/O error: {0}")]
    IoError(#[from] std::io::Error),

    /// JSON parsing error
    #[cfg(feature = "serde")]
    #[error("JSON error: {0}")]
    JsonError(#[from] serde_json::Error),

    /// FHIRPath evaluation error
    #[error("FHIRPath evaluation error: {message}")]
    EvaluationError {
        /// Error message describing the evaluation failure
        message: String,
    },

    /// Generic error with message
    #[error("Model error: {message}")]
    Generic {
        /// Error message describing the generic failure
        message: String,
    },
}

impl ModelError {
    /// A failed cache load can have several concurrent waiters. Keep the
    /// original error for a sole caller. Other waiters need an owned error
    /// with the same variant and message, even for non-Clone I/O and JSON errors.
    #[cfg(feature = "caching")]
    pub(crate) fn from_shared(error: std::sync::Arc<Self>) -> Self {
        let error = match std::sync::Arc::try_unwrap(error) {
            Ok(error) => return error,
            Err(shared) => shared,
        };
        match error.as_ref() {
            Self::TypeNotFound { type_name } => Self::type_not_found(type_name),
            Self::PropertyNotFound {
                type_name,
                property,
            } => Self::property_not_found(type_name, property),
            Self::SchemaLoadError { message } => Self::schema_load_error(message),
            Self::ValidationError { message } => Self::validation_error(message),
            Self::ConstraintError {
                constraint_key,
                message,
            } => Self::constraint_error(constraint_key, message),
            Self::ReferenceError { reference, message } => {
                Self::reference_error(reference, message)
            }
            Self::TypeIncompatibility { expected, actual } => {
                Self::type_incompatibility(expected, actual)
            }
            Self::InvalidConfiguration { message } => Self::invalid_configuration(message),
            Self::EvaluationError { message } => Self::evaluation_error(message),
            Self::Generic { message } => Self::generic(message),
            Self::IoError(e) => Self::IoError(match e.raw_os_error() {
                Some(code) => std::io::Error::from_raw_os_error(code),
                None => std::io::Error::new(e.kind(), e.to_string()),
            }),
            #[cfg(feature = "serde")]
            Self::JsonError(e) => Self::JsonError(serde::de::Error::custom(e)),
        }
    }

    /// Create a type not found error
    pub fn type_not_found(type_name: impl Into<String>) -> Self {
        Self::TypeNotFound {
            type_name: type_name.into(),
        }
    }

    /// Create a property not found error
    pub fn property_not_found(type_name: impl Into<String>, property: impl Into<String>) -> Self {
        Self::PropertyNotFound {
            type_name: type_name.into(),
            property: property.into(),
        }
    }

    /// Create a schema loading error
    pub fn schema_load_error(message: impl Into<String>) -> Self {
        Self::SchemaLoadError {
            message: message.into(),
        }
    }

    /// Create a validation error
    pub fn validation_error(message: impl Into<String>) -> Self {
        Self::ValidationError {
            message: message.into(),
        }
    }

    /// Create a constraint error
    pub fn constraint_error(constraint_key: impl Into<String>, message: impl Into<String>) -> Self {
        Self::ConstraintError {
            constraint_key: constraint_key.into(),
            message: message.into(),
        }
    }

    /// Create a reference error
    pub fn reference_error(reference: impl Into<String>, message: impl Into<String>) -> Self {
        Self::ReferenceError {
            reference: reference.into(),
            message: message.into(),
        }
    }

    /// Create a type incompatibility error
    pub fn type_incompatibility(expected: impl Into<String>, actual: impl Into<String>) -> Self {
        Self::TypeIncompatibility {
            expected: expected.into(),
            actual: actual.into(),
        }
    }

    /// Create an invalid configuration error
    pub fn invalid_configuration(message: impl Into<String>) -> Self {
        Self::InvalidConfiguration {
            message: message.into(),
        }
    }

    /// Create an evaluation error
    pub fn evaluation_error(message: impl Into<String>) -> Self {
        Self::EvaluationError {
            message: message.into(),
        }
    }

    /// Create a generic error
    pub fn generic(message: impl Into<String>) -> Self {
        Self::Generic {
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_creation() {
        let error = ModelError::type_not_found("Patient");
        assert!(matches!(error, ModelError::TypeNotFound { .. }));
        assert_eq!(error.to_string(), "Type not found: Patient");

        let error = ModelError::property_not_found("Patient", "name");
        assert!(matches!(error, ModelError::PropertyNotFound { .. }));
        assert_eq!(
            error.to_string(),
            "Property 'name' not found on type 'Patient'"
        );
    }

    #[cfg(feature = "caching")]
    #[test]
    fn concurrent_cache_errors_keep_their_variant_and_message() {
        use std::sync::Arc;
        for error in [
            ModelError::validation_error("retry later"),
            ModelError::IoError(std::io::Error::new(std::io::ErrorKind::TimedOut, "timeout")),
            #[cfg(feature = "serde")]
            ModelError::JsonError(serde_json::from_str::<serde_json::Value>("{").unwrap_err()),
        ] {
            let source = Arc::new(error);
            let waiter = ModelError::from_shared(source.clone());
            assert_eq!(
                std::mem::discriminant(source.as_ref()),
                std::mem::discriminant(&waiter)
            );
            assert_eq!(source.to_string(), waiter.to_string());
        }
    }

    #[test]
    fn test_error_chain() {
        let io_error = std::io::Error::new(std::io::ErrorKind::NotFound, "file not found");
        let model_error = ModelError::from(io_error);
        assert!(matches!(model_error, ModelError::IoError(_)));
    }
}
