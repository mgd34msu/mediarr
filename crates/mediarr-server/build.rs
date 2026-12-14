//! Fails the build with a clear message when the web interface has not been built yet.

use std::path::Path;

fn main() {
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    if !dist.join("index.html").is_file() {
        panic!(
            "web interface is not built: {} is missing. Run `bun install && bun run build` in web/ (or scripts/build-release).",
            dist.join("index.html").display()
        );
    }
}
