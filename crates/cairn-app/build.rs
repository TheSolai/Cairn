use std::path::PathBuf;

/// Sets the runtime search path on the `cairn` binary.
///
/// Cargo does not propagate link arguments from a dependency's build script to the
/// final executable, so the rpath that finds `libcairnbridge.dylib` has to be set
/// here, by the crate that owns the binary.
///
/// Two paths are registered:
///   * `<target>/cairn-bridge` — where the bridge is built, for `cargo run` and
///     `cargo test`;
///   * `@executable_path/../Frameworks` — where the bridge lives inside the shipped
///     `Cairn.app` bundle.
///
/// The build-time path is harmless at runtime: dyld skips an rpath that does not
/// exist, and falls through to the bundle path.
fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .expect("could not locate the workspace root");

    let bridge_dir = root.join("target").join("cairn-bridge");
    // CARGO_TARGET_DIR overrides the default layout.
    let bridge_dir = match std::env::var("CARGO_TARGET_DIR") {
        Ok(dir) => PathBuf::from(dir).join("cairn-bridge"),
        Err(_) => bridge_dir,
    };

    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", bridge_dir.display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
}
