//! Every text file under rust/ must use LF (the project rule; see rust/.gitattributes). Fails on any CRLF.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test: a failure should stop it

use std::path::Path;

const SKIP_DIRS: &[&str] = &["target", "dist", ".git", "reference", "actual"];
const SKIP_EXT: &[&str] = &["ps1", "bat", "png", "ttf", "otf", "woff2", "exe", "lock"];

fn walk(dir: &Path, bad: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(&p, bad);
            }
            continue;
        }
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
        if SKIP_EXT.contains(&ext) {
            continue;
        }
        let Ok(data) = std::fs::read(&p) else { continue };
        if data.contains(&0) {
            continue; // binary
        }
        if data.windows(2).any(|w| w == b"\r\n") {
            bad.push(p.display().to_string());
        }
    }
}

#[test]
fn no_crlf_anywhere_in_rust_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut bad = vec![];
    walk(&root, &mut bad);
    assert!(bad.is_empty(), "CRLF line endings (convert to LF):\n{}", bad.join("\n"));
}
