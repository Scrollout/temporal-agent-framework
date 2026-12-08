// Generates the control API client from the OpenAPI contract at build time.
// The contract path is relative to the repository root (the whole repo is checked out).
use std::{env, fs, path::Path};

const SPEC: &str = "../../services/control-api/api/v1/openapi.yaml";

fn main() {
    println!("cargo:rerun-if-changed={SPEC}");
    println!("cargo:rerun-if-changed=build.rs");

    let text = fs::read_to_string(SPEC).expect("read openapi.yaml");
    let spec: openapiv3::OpenAPI = serde_yaml::from_str(&text).expect("parse openapi.yaml");

    // Builder interface: one request builder per operation (e.g. `client.runs_start().body(..).send()`).
    let mut settings = progenitor::GenerationSettings::default();
    settings.with_interface(progenitor::InterfaceStyle::Builder);
    let generator = progenitor::Generator::build(&settings, &spec).expect("build generator");
    let tokens = generator.generate_sdk().into_stream();
    let ast = syn::parse2(tokens).expect("parse generated tokens");
    let code = prettyplease::unparse(&ast);

    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("control_api_client.rs");
    fs::write(out, code).expect("write generated client");
}
