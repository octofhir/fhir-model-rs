//! Decode the flat fields of a CodeSystem/$lookup result.

use super::parameters::{Parameters, single};
use super::{ConceptProperty, LookupResult};
use crate::error::{ModelError, Result};
use serde_json::Value;

fn invalid(reason: &str) -> ModelError {
    ModelError::validation_error(format!("invalid $lookup response: {reason}"))
}

pub(super) fn parse(params: &Parameters) -> Result<LookupResult> {
    let display = params.string("display")?;
    let mut definition = params.string("definition")?;
    let mut properties = Vec::new();
    for item in params.repeated("property") {
        if let Some(property) = property(item)? {
            if definition.is_none()
                && property.code == "definition"
                && property.property_type.as_deref() == Some("string")
            {
                definition = Some(property.value.clone());
            }
            properties.push(property);
        }
    }
    if display.is_none()
        && definition.is_none()
        && properties.is_empty()
        && params.string("name")?.is_none()
    {
        return Err(invalid("missing concept details"));
    }
    Ok(LookupResult {
        display,
        definition,
        properties,
    })
}

fn property(item: &Value) -> Result<Option<ConceptProperty>> {
    let parts = item["part"]
        .as_array()
        .ok_or_else(|| invalid("missing property parts"))?;
    let code = single(parts, &["code"])?
        .and_then(|p| {
            p["valueCode"]
                .as_str()
                .or_else(|| p["valueString"].as_str())
        })
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("missing property code"))?;

    // A grouping property may have only subproperties. The flat public
    // representation has no value to expose for that group.
    let Some(part) = single(parts, &["value"])? else {
        return Ok(None);
    };
    let mut values = part
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| name.starts_with("value"));
    let (name, raw) = values
        .next()
        .ok_or_else(|| invalid("missing property value"))?;
    if values.next().is_some() {
        return Err(invalid("multiple property value types"));
    }
    // Keep primitive values usable by decimal and boolean consumers. A Coding
    // must retain its system, version and display as well as the code itself.
    let (kind, value) = match (name.as_str(), raw) {
        ("valueCode", Value::String(s)) => ("code", s.clone()),
        ("valueString", Value::String(s)) => ("string", s.clone()),
        ("valueDateTime", Value::String(s)) => ("dateTime", s.clone()),
        ("valueInteger", Value::Number(n)) if n.is_i64() => ("integer", n.to_string()),
        ("valueDecimal", Value::Number(n)) => ("decimal", n.to_string()),
        ("valueBoolean", Value::Bool(b)) => ("boolean", b.to_string()),
        ("valueCoding", Value::Object(_)) => ("Coding", raw.to_string()),
        _ => return Err(invalid("invalid property value type")),
    };
    let property_type = single(parts, &["type"])?
        .and_then(|p| p["valueCode"].as_str())
        .unwrap_or(kind);
    Ok(Some(ConceptProperty {
        code: code.to_owned(),
        value,
        property_type: Some(property_type.to_owned()),
    }))
}
