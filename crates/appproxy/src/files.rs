//! The files of a directory, served as they are: the public files of a server,
//! and the frontend somebody brings.
//!
//! Nothing below the root is served that is not a file of the root: a path
//! that names a parent directory is refused, and so is one that leaves the
//! root through a symbolic link.

use crate::pages;
use crate::server::{full, html, text};
use containerproxy::proxy::ProxyBody;
use http::{Response, StatusCode};
use std::path::{Path, PathBuf};

/// The largest file that is served, in bytes.
const LARGEST: u64 = 64 * 1024 * 1024;

/// One entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub directory: bool,
}

/// The entries of a directory: directories first, then files, each by name.
/// Nothing whose name starts with a dot is listed, and neither is a symbolic
/// link that points outside the directory.
pub fn list(root: &Path) -> Vec<Entry> {
    let Ok(reader) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = reader
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let path = entry.path();
            let metadata = std::fs::metadata(&path).ok()?;
            Some(Entry {
                name,
                directory: metadata.is_dir(),
            })
        })
        .collect();
    entries.sort_by(|left, right| {
        right
            .directory
            .cmp(&left.directory)
            .then_with(|| left.name.cmp(&right.name))
    });
    entries
}

/// The content type of a file, from what its name ends with.
pub fn content_type(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("json") | Some("map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/vnd.microsoft.icon",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("txt") | Some("md") | Some("csv") => "text/plain; charset=utf-8",
        Some("xml") => "application/xml",
        Some("pdf") => "application/pdf",
        Some("wasm") => "application/wasm",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Where the segments of a path point below the root, or nothing when they
/// would leave it.
fn resolve(root: &Path, rest: &[&str]) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    for segment in rest {
        let decoded = crate::login::decode(segment);
        if decoded.is_empty()
            || decoded == "."
            || decoded == ".."
            || decoded.contains('/')
            || decoded.contains('\\')
            || decoded.contains('\0')
        {
            return None;
        }
        path.push(decoded);
    }
    Some(path)
}

/// A file below the root, a listing of the directory the path names, or 404.
///
/// The site is the name of this server, which a listing shows in its bar. The
/// prefix is the path the root is served at, and is what a listing links
/// to. The index names the file of a directory that is served when it is
/// there; when it is set, a path that names nothing and has no extension is
/// answered with the index of the root, which is what a frontend that routes
/// in the browser needs. The last argument says whether a directory without
/// that file is listed or refused.
pub async fn serve(
    site: &str,
    root: &Path,
    prefix: &str,
    rest: &[&str],
    index: Option<&str>,
    listing: bool,
) -> Response<ProxyBody> {
    let Some(path) = resolve(root, rest) else {
        return text(StatusCode::NOT_FOUND, "no such file\n");
    };
    let Ok(canonical) = tokio::fs::canonicalize(&path).await else {
        return missing(root, rest, index).await;
    };
    if !canonical.starts_with(root) {
        return text(StatusCode::NOT_FOUND, "no such file\n");
    }
    let Ok(metadata) = tokio::fs::metadata(&canonical).await else {
        return text(StatusCode::NOT_FOUND, "no such file\n");
    };
    if metadata.is_dir() {
        if let Some(name) = index {
            let file = canonical.join(name);
            if let Ok(metadata) = tokio::fs::metadata(&file).await
                && metadata.is_file()
            {
                return file_answer(&file, metadata.len()).await;
            }
        }
        if !listing {
            return text(StatusCode::NOT_FOUND, "no such file\n");
        }
        let entries = list(&canonical);
        // The links of the listing lead to this directory, not to the root.
        let here = if rest.is_empty() {
            prefix.to_string()
        } else {
            format!("{prefix}{}/", rest.join("/"))
        };
        return html(
            StatusCode::OK,
            pages::directory(site, &canonical, &here, &entries),
        );
    }
    file_answer(&canonical, metadata.len()).await
}

/// What a path that names nothing gets: the index of the root, when the last
/// segment has no extension and the root has an index; 404 otherwise.
async fn missing(root: &Path, rest: &[&str], index: Option<&str>) -> Response<ProxyBody> {
    let last = rest.last().copied().unwrap_or_default();
    let looks_like_a_file = crate::login::decode(last).contains('.');
    if let Some(name) = index
        && !looks_like_a_file
    {
        let file = root.join(name);
        if let Ok(metadata) = tokio::fs::metadata(&file).await
            && metadata.is_file()
        {
            return file_answer(&file, metadata.len()).await;
        }
    }
    text(StatusCode::NOT_FOUND, "no such file\n")
}

async fn file_answer(path: &Path, length: u64) -> Response<ProxyBody> {
    if length > LARGEST {
        return text(StatusCode::PAYLOAD_TOO_LARGE, "the file is too large\n");
    }
    let Ok(body) = tokio::fs::read(path).await else {
        return text(StatusCode::NOT_FOUND, "no such file\n");
    };
    // A page that changes is asked for again; anything else may be kept.
    let cache = if content_type(path).starts_with("text/html") {
        "no-cache"
    } else {
        "public, max-age=300"
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(http::header::CONTENT_TYPE, content_type(path))
        .header(http::header::CACHE_CONTROL, cache)
        .body(full(body))
        .expect("a response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_content_type_comes_from_the_name() {
        assert_eq!(
            content_type(Path::new("a/index.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            content_type(Path::new("a/app.JS")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("a/logo.svg")), "image/svg+xml");
        assert_eq!(
            content_type(Path::new("a/data")),
            "application/octet-stream"
        );
    }

    #[test]
    fn a_path_that_leaves_the_root_is_refused() {
        let root = Path::new("/srv/files");
        assert_eq!(resolve(root, &["a", "b.txt"]), Some(root.join("a/b.txt")));
        assert_eq!(resolve(root, &["a%2Fb"]), None, "a slash in a segment");
        assert_eq!(resolve(root, &[".."]), None);
        assert_eq!(resolve(root, &["a", "..", ".."]), None);
        assert_eq!(resolve(root, &["%2e%2e"]), None);
        assert_eq!(resolve(root, &[""]), None);
        assert_eq!(resolve(root, &[]), Some(root.to_path_buf()));
    }
}
