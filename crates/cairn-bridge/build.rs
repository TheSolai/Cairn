use std::path::{Path, PathBuf};
use std::process::Command;

/// Builds the Swift bridge dylib and links it into the Rust binary.
///
/// FoundationModels is Swift-only and macOS 27 ships no on-disk `libswiftCore`, so
/// the Swift runtime cannot be linked statically into a Rust binary. The bridge is
/// therefore a dylib with an `@rpath` install name, and the Rust binary carries two
/// rpaths: the build directory (for `cargo run`) and `@executable_path/../Frameworks`
/// (for the shipped .app bundle).
fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let swift_src = manifest
        .parent()
        .and_then(|p| p.parent())
        .map(|root| root.join("swift/CairnBridge/Sources/CairnBridge/CairnBridge.swift"))
        .expect("could not locate swift bridge source");

    println!("cargo:rerun-if-changed={}", swift_src.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // The dylib is built into a fixed directory rather than OUT_DIR, because Cargo
    // does not propagate link arguments from a library's build script to the final
    // executable — and the rpath that finds this dylib has to be set by the binary
    // crate's own build script. A predictable path lets both compute it.
    let bridge_dir = bridge_dir();
    let _ = std::fs::create_dir_all(&bridge_dir);
    let dylib = bridge_dir.join("libcairnbridge.dylib");

    // Only rebuild the dylib when the source is newer than the artefact.
    let needs_build = !dylib.exists()
        || std::fs::metadata(&dylib)
            .and_then(|m| m.modified())
            .ok()
            .zip(std::fs::metadata(&swift_src).and_then(|m| m.modified()).ok())
            .map(|(built, src)| src > built)
            .unwrap_or(true);

    if needs_build {
        let swiftc = swiftc_path();
        let sdk = sdk_path();
        let mut cmd = Command::new(&swiftc);
        if let Some(sdk) = &sdk {
            cmd.arg("-sdk").arg(sdk);
        }
        let status = cmd
            .current_dir(&out_dir)
            .args([
                "-O",
                "-parse-as-library",
                "-emit-library",
                "-module-name",
                "CairnBridge",
                "-Xlinker",
                "-install_name",
                "-Xlinker",
                "@rpath/libcairnbridge.dylib",
                "-o",
            ])
            .arg(&dylib)
            .arg(&swift_src)
            .status()
            .unwrap_or_else(|e| panic!("failed to run {}: {e}", swiftc.display()));

        if !status.success() {
            panic!(
                "swift bridge compilation failed: {} {}",
                swiftc.display(),
                swift_src.display()
            );
        }
    }

    println!("cargo:rustc-link-search=native={}", bridge_dir.display());
    println!("cargo:rustc-link-lib=dylib=cairnbridge");
    // Lets this crate's own tests find the dylib.
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", bridge_dir.display());
}

/// The fixed directory the bridge dylib is built into.
///
/// The app crate's build script computes this the same way, so the rpath it sets on
/// the final binary actually points at the dylib.
pub fn bridge_dir() -> PathBuf {
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
            manifest
                .parent()
                .and_then(|p| p.parent())
                .map(|p| p.join("target"))
                .unwrap_or_else(|| PathBuf::from("target"))
        });
    target.join("cairn-bridge")
}

/// Prefers the Xcode toolchain so the bridge is built against the full SDK.
fn swiftc_path() -> PathBuf {
    if let Ok(dir) = std::env::var("DEVELOPER_DIR") {
        let candidate = Path::new(&dir).join("Toolchains/XcodeDefault.xctoolchain/usr/bin/swiftc");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("swiftc")
}

/// Resolves the macOS SDK to compile against.
///
/// This matters more than it looks. `xcrun --show-sdk-path` on this machine returns the
/// **CommandLineTools** SDK, which is version 27.2 and does *not* ship the
/// `FoundationModelsMacros` plugin — compiling `@Generable` against it fails with
/// "plugin for module 'FoundationModelsMacros' not found". The **Xcode** SDK (27.0) does
/// ship it. So the SDK is pinned explicitly to the Xcode platform SDK.
fn sdk_path() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("DEVELOPER_DIR") {
        roots.push(PathBuf::from(dir));
    }
    if let Ok(out) = Command::new("xcode-select").arg("-p").output() {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                roots.push(PathBuf::from(p));
            }
        }
    }
    for root in roots {
        let candidate = root
            .join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    // Fall back to whatever xcrun reports.
    if let Ok(out) = Command::new("xcrun").arg("--show-sdk-path").output() {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                return Some(PathBuf::from(p));
            }
        }
    }
    None
}
