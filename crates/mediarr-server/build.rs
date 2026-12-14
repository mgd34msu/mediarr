//! Fails the build with a clear message when the web interface has not been built yet.

use std::path::PathBuf;

fn main() {
    // Read when the script runs, not when it was compiled: a build directory shared by several
    // checkouts would otherwise look in the checkout that first compiled the script.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let dist = PathBuf::from(manifest).join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    if !dist.join("index.html").is_file() {
        panic!(
            "web interface is not built: {} is missing. Run `bun install && bun run build` in web/ (or scripts/build-release).",
            dist.join("index.html").display()
        );
    }
}
