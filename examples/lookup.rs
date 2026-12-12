//! Inspect the display, definition and typed properties of a code.
//! Run with --features http-client --example lookup -- BASE SYSTEM CODE [PROPERTY...]

use octofhir_fhir_model::{HttpTerminologyProvider, ModelError, Result, TerminologyProvider};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [base, canonical, code, properties @ ..] = args.as_slice() else {
        return Err(ModelError::invalid_configuration(
            "usage: lookup BASE_URL SYSTEM[|VERSION] CODE [PROPERTY...]",
        ));
    };
    let (system, version) = match canonical.split_once('|') {
        Some((system, version)) => (system, Some(version)),
        None => (canonical.as_str(), None),
    };
    let filters = (!properties.is_empty()).then(|| properties.iter().map(String::as_str).collect());
    let provider = HttpTerminologyProvider::new(base.clone())?;
    let concept = provider.lookup_code(system, code, version, filters).await?;

    println!("{}", concept.display.as_deref().unwrap_or(code));
    if let Some(definition) = concept.definition {
        println!("{definition}");
    }
    for property in concept.properties {
        let kind = property.property_type.as_deref().unwrap_or("unknown");
        println!("{} ({kind}) = {}", property.code, property.value);
    }
    Ok(())
}
