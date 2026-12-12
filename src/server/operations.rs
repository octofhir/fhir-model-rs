//! Operation requests retain typed Parameters and borrow embedded resources.
use super::{HttpServerProvider, search::query_pairs};
use crate::{ModelError, Result};
use serde::ser::{Serialize, SerializeStruct, Serializer};
use serde_json::{Value, json};
use std::borrow::Cow;

// Serializing a borrowed resource directly avoids cloning every nested
// string, object and array in a large Bundle just to wrap it in Parameters.
enum Parameter<'a> {
    Resource(&'static str, &'a Value),
    Entry(Cow<'a, Value>),
}

impl Serialize for Parameter<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Self::Entry(entry) => entry.serialize(serializer),
            Self::Resource(name, value) => {
                let mut item = serializer.serialize_struct("Parameter", 2)?;
                item.serialize_field("name", name)?;
                item.serialize_field("resource", value)?;
                item.end()
            }
        }
    }
}

#[derive(Default)]
struct Parameters<'a>(Vec<Parameter<'a>>);

impl Serialize for Parameters<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut resource = serializer.serialize_struct("Parameters", 2)?;
        resource.serialize_field("resourceType", "Parameters")?;
        resource.serialize_field("parameter", &self.0)?;
        resource.end()
    }
}

impl<'a> Parameters<'a> {
    fn resource(&mut self, name: &'static str, resource: &'a Value) {
        self.0.push(Parameter::Resource(name, resource));
    }

    fn entry(&mut self, entry: Value) {
        self.0.push(Parameter::Entry(Cow::Owned(entry)));
    }

    fn extend(&mut self, entries: &'a [Value], reserved: &[&str]) -> Result<()> {
        for entry in entries {
            let name = entry["name"]
                .as_str()
                .filter(|name| !name.trim().is_empty())
                .ok_or_else(|| ModelError::validation_error("missing operation parameter name"))?;
            check_name(name, reserved)?;
            let fields = entry
                .as_object()
                .into_iter()
                .flat_map(|obj| obj.keys())
                .filter(|key| {
                    matches!(key.as_str(), "part" | "resource")
                        || (key.starts_with("value") && key.len() > 5)
                });
            if fields.count() != 1 {
                return Err(ModelError::validation_error(
                    "expected one value[x], resource or part in operation parameter",
                ));
            }
            self.0.push(Parameter::Entry(Cow::Borrowed(entry)));
        }
        Ok(())
    }
}

fn check_name(name: &str, reserved: &[&str]) -> Result<()> {
    if reserved.contains(&name) {
        return Err(ModelError::validation_error(
            "operation parameter conflicts with an explicit argument",
        ));
    }
    Ok(())
}

/// A typed parameter list can include repeating, nested and resource-valued
/// entries. A URL string or flat map is a separate, primitive-only input.
fn typed_entries(input: &Value) -> Result<Option<&[Value]>> {
    match input.get("resourceType") {
        None if input.is_null() => Ok(Some(&[])),
        None => Ok(None),
        Some(kind) if kind == "Parameters" => match input.get("parameter") {
            None => Ok(Some(&[])),
            Some(Value::Array(entries)) => Ok(Some(entries)),
            _ => Err(ModelError::validation_error("expected a parameter array")),
        },
        _ => Err(ModelError::validation_error(
            "expected a Parameters resource",
        )),
    }
}

impl HttpServerProvider {
    pub(super) async fn validate_request(
        &self,
        resource: &Value,
        mode: &str,
        additional: &Value,
    ) -> Result<Option<Value>> {
        let kind = resource["resourceType"]
            .as_str()
            .ok_or_else(|| ModelError::validation_error("validation requires a resourceType"))?;
        let mut url = if matches!(mode, "update" | "delete") {
            let id = resource["id"].as_str().ok_or_else(|| {
                ModelError::validation_error("update and delete validation require a resource id")
            })?;
            self.endpoint.url([kind, id, "$validate"])?
        } else {
            self.endpoint.url([kind, "$validate"])?
        };
        let reserved = ["mode", "resource"];
        if let Some(entries) = typed_entries(additional)? {
            let mut body = Parameters::default();
            body.resource("resource", resource);
            if !mode.is_empty() {
                body.entry(json!({"name":"mode","valueCode":mode}));
            }
            body.extend(entries, &reserved)?;
            return self.write(self.client.post(url), "validate", &body).await;
        }

        // With only simple options, FHIR allows a direct resource body.
        // This also avoids guessing the profile type (uri or canonical).
        let mut pairs = query_pairs(additional)?;
        for (name, _) in &pairs {
            check_name(name, &reserved)?;
        }
        if !mode.is_empty() {
            pairs.push(("mode".into(), mode.into()));
        }
        if !pairs.is_empty() {
            url.query_pairs_mut().extend_pairs(pairs);
        }
        self.write(self.client.post(url), "validate", resource)
            .await
    }
}
