<p align="center"><img src=".github/banner.png" alt="octo/fhir-model — One FHIR model contract, many engines" width="100%"></p>

<p align="center"><b>The shared async traits FHIRPath engines, validators and servers use to talk about FHIR types, terminology and data.</b></p>

<p align="center">
  <a href="https://github.com/octofhir/fhir-model-rs/actions/workflows/ci.yml"><img src="https://github.com/octofhir/fhir-model-rs/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/octofhir-fhir-model"><img src="https://img.shields.io/crates/v/octofhir-fhir-model.svg" alt="crates.io"></a>
  <a href="https://docs.rs/octofhir-fhir-model"><img src="https://docs.rs/octofhir-fhir-model/badge.svg" alt="docs.rs"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

Core FHIR model abstractions and ModelProvider trait for FHIRPath type-aware evaluation.

## Overview

This crate provides the foundational types and traits for FHIR model integration with FHIRPath engines. It serves as an intermediate dependency to break circular dependencies between FHIRPath implementations and FHIR schema libraries.

## Architecture

The crate defines a small set of `async` traits (via `async-trait`) that concrete
implementations plug into:

- **`ModelProvider`** - FHIR type information: `get_type`, `get_element_type`,
  `get_elements`, choice and union types, resource/complex/primitive type lists and the
  FHIR version. `EmptyModelProvider` and `LiteModelProvider` are included;
  [octofhir-fhirschema](https://crates.io/crates/octofhir-fhirschema) provides
  schema-backed implementations.
- **`TerminologyProvider`** - `validate_code`, `expand_valueset`, `translate_code`,
  `lookup_code`, `subsumes` and friends. `NoOpTerminologyProvider` is included;
  `HttpTerminologyProvider` and `CachedTerminologyProvider` sit behind features.
- **`FhirPathEvaluator` / `ValidationProvider`** - hooks for constraint evaluation and
  profile conformance checks.
- **`ServerProvider`** - `read`, `create`, `update` and related calls against a FHIR
  server (`NoOpServerProvider`, and `HttpServerProvider` behind `http-client`).

## Features

Choose features according to where your FHIR model runs.

| Use case | Cargo configuration |
| --- | --- |
| Model and evaluator traits with JSON values | `default-features = false` |
| Serialize model and decimal results | Default (`serde`) |
| Cache a local terminology provider without HTTP | `default-features = false, features = ["caching"]` |
| Call a FHIR or terminology server without a cache | `default-features = false, features = ["http-client"]` |
| Use the cached HTTP `DefaultTerminologyProvider` | `features = ["http-client", "caching"]` |

## Installation

Add this to your `Cargo.toml`:

```toml
[dependencies]
octofhir-fhir-model = "0.1"
```

With the HTTP terminology/server clients and caching:

```toml
[dependencies]
octofhir-fhir-model = { version = "0.1", features = ["http-client", "caching"] }
```

## Usage

### Inspecting types through a ModelProvider

```rust
use octofhir_fhir_model::{ModelProvider, Result};

async fn inspect_type(provider: &dyn ModelProvider, type_name: &str) -> Result<()> {
    if let Some(type_info) = provider.get_type(type_name).await? {
        println!("Type: {}", type_info.type_name);
    }

    for element in provider.get_elements(type_name).await? {
        println!("  Element: {} ({})", element.name, element.element_type);
    }

    println!("FHIR version: {:?}", provider.get_fhir_version().await?);
    Ok(())
}
```

### Search a FHIR server

Enable `http-client` for `HttpServerProvider`. A flat object with
`resourceType` selects a type search. Arrays repeat a filter. This example
submits a form to `/fhir/Patient/_search` and reads the returned Bundle.

```rust
use octofhir_fhir_model::{HttpServerProvider, Result, ServerProvider};
use serde_json::json;

async fn patients(base: &str) -> Result<()> {
    let server = HttpServerProvider::new(base.to_owned())?;
    let filters = json!({
        "resourceType": "Patient",
        "identifier": ["urn:example|a+b", "urn:example|other"],
        "_count": 10
    });
    if let Some(bundle) = server.search(true, &filters).await? {
        println!("Reported total {:?}", bundle["total"].as_u64());
    }
    Ok(())
}
```

For a system search, pass a FHIR Parameters resource with primitive values
or a URL-encoded string such as `_type=Patient&phone=%2B123`.
Pass `false` as the first argument for GET. The `everything` method accepts
the same filters or JSON null for an unfiltered request.

`HttpServerProvider::with_client` and `HttpTerminologyProvider::with_client`
accept clones of the same `reqwest::Client` to reuse its connection pool.
Both providers retain gateway paths and query parameters in requests.
Their public base URLs omit credentials and query parameters. Switching to
another server with `with_base_url` uses a fresh default client to keep
private headers scoped to the original server.

### Validating a resource

The HTTP provider accepts a FHIR Parameters resource with typed options or
a URL-encoded query. Pass JSON null when there are no additional options.
Set the mode once. Use an empty string for general validation and include
the resource id when validating an update or deletion.

```rust,no_run
use octofhir_fhir_model::{HttpServerProvider, Result, ServerProvider};
use serde_json::{Value, json};

async fn validate(server: &HttpServerProvider, patient: &Value) -> Result<Option<Value>> {
    let options = json!({
        "resourceType": "Parameters",
        "parameter": [{
            "name": "profile",
            "valueCanonical": "https://example.org/StructureDefinition/local-patient|1.0"
        }]
    });
    server.validate(patient, "update", &options).await
}
```

The operation serializes the input resource by reference. Run
`cargo bench --no-default-features --features http-client --bench validate`
to measure three requests with 15,000 entries each against a local responder.
This measures encoding, loopback transport and response handling. The
responder returns a fixed OperationOutcome.

### Applying definitions and transforming content

`apply` uses the stored PlanDefinition or ActivityDefinition when the
resource has an id. Omit the id to send an inline definition. Use typed
Parameters for complex options. Simple reference options such as
`encounter=Encounter%2F123` can also be sent as a query string.

For `transform`, a StructureMap with an id selects the stored map. A
source URI string selects a map by URI. R5 servers can also receive the
complete StructureMap inline when the resource has no id.

### Looking up a code on a terminology server

The [lookup example](examples/lookup.rs) uses only the `http-client` feature.
Run it against a local FHIR endpoint with a CodeSystem it knows. Append
`|VERSION` to the system URI to select a version. Each trailing property
becomes a separate `property` query parameter.

```sh
cargo run --no-default-features --features http-client --example lookup -- \
  http://localhost:8080/fhir http://hl7.org/fhir/address-use home
```

`LookupResult` exposes the display, definition and top-level properties.
`ConceptProperty.value` holds plain text for primitives, including numbers,
and a JSON object string for a `Coding`. Check `property_type` before parsing.
Nested property groups are omitted. The HTTP provider returns an error if
the request fails or the response cannot be interpreted.

### Share expansions and lookups across validation tasks

Enable `caching` to wrap a provider. Parallel requests for the same unfiltered
expansion share one load. `expand_valueset_shared` returns an `Arc` so the
tasks can read the same concept list without duplicating its strings.
For large definitions and property lists, `lookup_code_shared(system, code, version)`
shares the complete lookup in the same way. The regular `expand_valueset` and
`lookup_code` methods return owned copies. Filtered queries bypass the cache.

```rust
use octofhir_fhir_model::{CachedTerminologyProvider, Result, TerminologyProvider};

async fn inspect_page(
    provider: &CachedTerminologyProvider<impl TerminologyProvider>,
    canonical: &str,
) -> Result<()> {
    let page = provider.expand_valueset_shared(canonical).await?;
    println!("Received {} concepts, reported total {:?}", page.contains.len(), page.total);
    Ok(())
}
```

A summary can represent a partial page. Use `expand_valueset_resource` when
you need the offset, nesting, inactive flags or other membership details.
The provider always fetches that full resource from its source.

## Modules

- **`error`** - Error types and result handling
- **`evaluation`** - Evaluation result values and conversions
- **`evaluator`** - `FhirPathEvaluator`, `ValidationProvider` and constraint types
- **`fhir_traits`** - Traits for FHIR primitives, references, choice and backbone elements
- **`prepared`** - Prepared resources and executable expressions
- **`provider`** - Core `ModelProvider` trait, `TypeInfo`, `ElementInfo`, `FhirVersion`
- **`server`** - `ServerProvider` trait and implementations
- **`terminology`** - `TerminologyProvider` trait, result types and implementations

## FHIR Version Support

This crate is designed to work with multiple FHIR versions through the `FhirVersion` enum:

- FHIR R4 (4.0.x)
- FHIR R4B (4.3.x)
- FHIR R5 (5.0.x)
- FHIR R6 (6.0.x)
- `Custom { version }` for anything else

## Development

### Prerequisites

- Rust 2024 edition or later
- [just](https://github.com/casey/just) command runner (optional, for convenience)

### Building

```bash
cargo build
```

Or using just:

```bash
just build
```

### Testing

```bash
cargo test --all-features
```

Or using just:

```bash
just test-all
```

### Documentation

Generate and open documentation:

```bash
cargo doc --no-deps --all-features --open
```

Or using just:

```bash
just doc-open
```

## Contributing

Contributions are welcome! Please feel free to submit a Pull Request.

### Development Workflow

1. Fork the repository
2. Create a feature branch
3. Make your changes
4. Run the test suite: `just test-all`
5. Run formatting and linting: `just fmt` and `just lint`
6. Submit a pull request

## License

This project is dual-licensed under either:

- **MIT License** ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)
- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE) or http://www.apache.org/licenses/LICENSE-2.0)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

## Acknowledgments

This project is part of the [OctoFHIR](https://github.com/octofhir) ecosystem for FHIR processing in Rust.
