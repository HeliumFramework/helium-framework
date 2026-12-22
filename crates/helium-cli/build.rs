use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let console_public = manifest_dir.join("../../console/.output/public");
    println!("cargo:rerun-if-changed={}", console_public.display());
    if !console_public.exists() {
        let _ = fs::create_dir_all(&console_public);
    }
}
