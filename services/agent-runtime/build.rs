// Generates the credential-broker token API client from its OpenAPI contract at build time.
// The image builds from this directory only, so the contract is a copy:
// `api/clients/credential-broker.openapi.yaml`. `tools/check-contracts.sh` and CI fail if the
// copy differs from `services/credential-broker/api/v1/openapi.yaml` (the source).
use std::{env, fs, path::Path};

const SPEC: &str = "api/clients/credential-broker.openapi.yaml";

fn main() {
    println!("cargo:rerun-if-changed={SPEC}");
    println!("cargo:rerun-if-changed=build.rs");

    let text = fs::read_to_string(SPEC).expect("read broker openapi.yaml");
    let spec: openapiv3::OpenAPI = serde_yaml::from_str(&text).expect("parse broker openapi.yaml");

    let mut settings = progenitor::GenerationSettings::default();
    settings.with_interface(progenitor::InterfaceStyle::Builder);
    let generator = progenitor::Generator::build(&settings, &spec).expect("build generator");
    let tokens = generator.generate_sdk().into_stream();
    let ast = syn::parse2(tokens).expect("parse generated tokens");
    let code = prettyplease::unparse(&ast);

    let out = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("broker_client.rs");
    fs::write(out, code).expect("write generated client");
}
