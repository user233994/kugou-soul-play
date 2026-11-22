//! Read-only audit using exactly the production lyrics loader; never prints lyric contents.
use std::path::Path;
fn main() {
    let root = std::env::args()
        .nth(1)
        .expect("usage: audit_folder <audio folder>");
    let mut files = 0;
    let mut embedded = 0;
    let mut timed = 0;
    let none = Path::new("__no_manual_import_for_readonly_audit__.lrc");
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("flac"))
        {
            continue;
        }
        files += 1;
        let doc = soul_lyrics::load(&path, none);
        if doc.source == "embedded" {
            embedded += 1;
        }
        if !doc.lines.is_empty() {
            timed += 1;
        }
        println!(
            "file={} source={} timed_lines={} plain_lines={} chars={} warnings={}",
            path.file_name().unwrap().to_string_lossy(),
            doc.source,
            doc.lines.len(),
            doc.plain_text.lines().count(),
            doc.plain_text.chars().count(),
            doc.warnings.len()
        );
    }
    println!("SUMMARY files={files} embedded={embedded} timed={timed}");
}
