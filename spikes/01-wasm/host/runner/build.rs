//! Reads the exact wasmtime version from Cargo.lock so the S15 cache key can
//! hold it (wasmtime itself only embeds the major version, see the report).
fn main() {
    println!("cargo:rerun-if-changed=../Cargo.lock");
    let lock = std::fs::read_to_string("../Cargo.lock").unwrap_or_default();
    let mut version = String::from("unknown");
    let mut it = lock.lines();
    while let Some(line) = it.next() {
        if line == "name = \"wasmtime\"" {
            if let Some(v) = it.next().and_then(|l| l.strip_prefix("version = ")) {
                version = v.trim_matches('"').to_string();
            }
            break;
        }
    }
    println!("cargo:rustc-env=WASMTIME_FULL_VERSION={version}");
}
