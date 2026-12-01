use std::env;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let proto_dir = format!("{manifest_dir}/../../proto");

    let protos = [
        "imauth/v1/common.proto",
        "imauth/v1/auth.proto",
        "imauth/v1/session.proto",
        "imauth/v1/credential.proto",
        "imauth/v1/browser.proto",
    ];

    // Verify all proto files exist before attempting compilation
    for proto in &protos {
        let full_path = std::path::Path::new(&proto_dir).join(proto);
        if !full_path.exists() {
            panic!("Proto file not found: {:?}", full_path);
        }
    }

    // Docker builds start from a clean checkout where the generated output
    // directory may not exist. tonic/prost does not create the full out_dir
    // path for us, so ensure it is present before invoking protoc.
    std::fs::create_dir_all("src/generated").expect("failed to create generated proto output dir");

    tonic_build::configure()
        .out_dir("src/generated")
        .compile_protos(&protos, &[&proto_dir])
        .unwrap_or_else(|e| {
            panic!(
                "Failed to compile protos.\n  proto_dir: {proto_dir}\n  protos: {protos:?}\n  error: {e}"
            );
        });
}
