//! Guard for the WebView2 arguments of the Windows program, which no test on Linux can see in action.
use std::path::Path;

fn scan(dir: &Path, found: &mut Vec<String>, seen: &mut usize) {
    // put together here so that this file does not find itself
    let banned = [
        concat!("in-process", "-gpu"),
        concat!("additional_browser", "_args"),
        concat!("additionalBrowser", "Args"),
    ];
    for entry in std::fs::read_dir(dir).expect("sources") {
        let path = entry.expect("entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if !matches!(name, "target" | "gen" | "node_modules" | "icons") {
                scan(&path, found, seen);
            }
        } else if name.ends_with(".rs") || name.ends_with(".json") || name.ends_with(".toml") {
            *seen += 1;
            let text = std::fs::read_to_string(&path).expect("read");
            for (i, line) in text.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                if banned.iter().any(|b| line.contains(b)) {
                    found.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
    }
}

#[test]
fn webview2_gets_no_arguments_of_ours() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (mut found, mut seen) = (Vec::new(), 0);
    scan(&root.join("src-tauri"), &mut found, &mut seen);
    scan(&root.join("crates"), &mut found, &mut seen);
    assert!(seen > 20, "the sources were not found");
    assert!(
        found.is_empty(),
        "an argument that breaks the drop-down lists on Windows is back (see src-tauri/src/main.rs): {found:?}"
    );
}
