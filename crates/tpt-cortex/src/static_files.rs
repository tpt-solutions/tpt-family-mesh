// SPDX-License-Identifier: MIT OR Apache-2.0
//! Serving the PWA build from the LAN. Path traversal is blocked by allowing
//! only normal path components and by checking the canonical result.

use std::path::{Component, Path, PathBuf};

/// Map a request path to a file under `root`. Returns `None` for anything
/// outside `root`, for missing files, and for directories without an index.
pub fn resolve(root: &Path, url_path: &str) -> Option<PathBuf> {
    let path_only = url_path.split(['?', '#']).next().unwrap_or("");
    let trimmed = path_only.trim_start_matches('/');
    let rel: PathBuf = if trimmed.is_empty() {
        PathBuf::from("index.html")
    } else {
        PathBuf::from(trimmed)
    };
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let candidate = root.join(&rel);
    let candidate = if candidate.is_dir() {
        candidate.join("index.html")
    } else {
        candidate
    };
    let canonical_root = root.canonicalize().ok()?;
    let canonical = candidate.canonicalize().ok()?;
    if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
        return None;
    }
    Some(canonical)
}

pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") | Some("webmanifest") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn site() -> PathBuf {
        // Unique per call: tests run in parallel and must not share a directory.
        static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("cortex-site-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("index.html"), "<html>").unwrap();
        fs::write(dir.join("assets/app.js"), "1").unwrap();
        fs::write(dir.join("sub.txt"), "x").unwrap();
        dir
    }

    #[test]
    fn serves_index_and_nested_files() {
        let root = site();
        assert_eq!(
            resolve(&root, "/"),
            Some(root.join("index.html").canonicalize().unwrap())
        );
        assert!(resolve(&root, "/assets/app.js").is_some());
        assert!(resolve(&root, "/assets/app.js?v=3").is_some());
    }

    #[test]
    fn blocks_traversal_and_absolute_paths() {
        let root = site();
        assert!(resolve(&root, "/../secret").is_none());
        assert!(resolve(&root, "/assets/../../secret").is_none());
        assert!(resolve(&root, "//etc/passwd").is_none());
        assert!(resolve(&root, "/%2e%2e/secret").is_none());
    }

    #[test]
    fn missing_and_directory_without_index_are_none() {
        let root = site();
        assert!(resolve(&root, "/nope.html").is_none());
        assert!(resolve(&root, "/assets").is_none());
    }

    #[test]
    fn content_types() {
        assert_eq!(
            content_type(Path::new("a.JS")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("a.wasm")), "application/wasm");
        assert_eq!(content_type(Path::new("a.bin")), "application/octet-stream");
    }
}
