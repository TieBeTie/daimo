//! The models a user needs, fetched at first start instead of shipped: a manifest names each file with its size and
//! its SHA-256, and a file is taken only when both match, so a broken or forged download is never used.

pub mod cred;
pub mod web;

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// the path under voice/, with forward slashes
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// where its author publishes it; none: at base_url + path, a copy of ours
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// The files of voice/catalog.json: where they are fetched from and which they are (its rows are read by app).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// the files are at base_url + path
    pub base_url: String,
    pub files: Vec<Entry>,
}

pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The manifest of the files under `root` in `folders` (paths relative to `root`).
pub fn describe(root: &Path, folders: &[&str], base_url: &str) -> std::io::Result<Manifest> {
    let mut files = Vec::new();
    fn walk(root: &Path, dir: &Path, out: &mut Vec<Entry>) -> std::io::Result<()> {
        let mut items: Vec<_> = std::fs::read_dir(dir)?.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for e in items {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out)?;
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push(Entry { path: rel, size: e.metadata()?.len(), sha256: sha256_of(&p)?, url: None });
            }
        }
        Ok(())
    }
    for f in folders {
        walk(root, &root.join(f), &mut files)?;
    }
    Ok(Manifest { base_url: base_url.into(), files })
}

/// The files that are not there yet, or not of their size (the hash is checked on fetching, not on every start).
pub fn missing<'a>(m: &'a Manifest, root: &Path) -> Vec<&'a Entry> {
    m.files.iter().filter(|e| std::fs::metadata(root.join(&e.path)).map(|md| md.len()).ok() != Some(e.size)).collect()
}

/// Fetches what is missing through `get` (a reader of a URL), each to a .part file that becomes the file only when
/// its size and hash match. `progress` hears each file as it is done.
pub fn fetch(
    m: &Manifest,
    root: &Path,
    get: &dyn Fn(&str) -> Result<Box<dyn Read>, String>,
    progress: &dyn Fn(&Entry),
) -> Result<usize, String> {
    let todo: Vec<Entry> = missing(m, root).into_iter().cloned().collect();
    for e in &todo {
        let dst = root.join(&e.path);
        let part = PathBuf::from(format!("{}.part", dst.display()));
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        }
        let url = e.url.clone().unwrap_or_else(|| format!("{}{}", m.base_url, e.path));
        let mut body = get(&url)?;
        let mut out = std::fs::File::create(&part).map_err(|err| format!("{}: {err}", part.display()))?;
        std::io::copy(&mut body, &mut out).map_err(|err| format!("{}: {err}", e.path))?;
        drop(out);
        let size = std::fs::metadata(&part).map(|md| md.len()).unwrap_or(0);
        let hash = sha256_of(&part).map_err(|err| err.to_string())?;
        if size != e.size || hash != e.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{}: got {size} bytes, sha256 {hash}; expected {} bytes, {}", e.path, e.size, e.sha256));
        }
        std::fs::rename(&part, &dst).map_err(|err| format!("{}: {err}", dst.display()))?;
        progress(e);
    }
    Ok(todo.len())
}

/// A reader of a URL over HTTPS.
pub fn http_get(url: &str) -> Result<Box<dyn Read>, String> {
    let r = web::get(url)?.call().map_err(|e| format!("{url}: {e}"))?;
    Ok(Box::new(r.into_body().into_reader()))
}

/// The same, with the size the server says (Content-Length), for a bar of bytes.
pub fn http_get_sized(url: &str) -> Result<(Box<dyn Read>, Option<u64>), String> {
    let r = web::get(url)?.call().map_err(|e| format!("{url}: {e}"))?;
    let size = r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    Ok((Box::new(r.into_body().into_reader()), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn models() -> (tempfile::TempDir, Manifest) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("models/a")).unwrap();
        std::fs::write(d.path().join("models/a/one.bin"), b"first model").unwrap();
        std::fs::write(d.path().join("models/two.bin"), b"second").unwrap();
        let m = describe(d.path(), &["models"], "https://example/").unwrap();
        (d, m)
    }

    #[test]
    fn a_manifest_names_each_file_with_its_size_and_hash() {
        let (_d, m) = models();
        let paths: Vec<_> = m.files.iter().map(|e| (e.path.as_str(), e.size)).collect();
        assert_eq!(paths, [("models/a/one.bin", 11), ("models/two.bin", 6)]);
        assert_eq!(m.files[1].sha256.len(), 64);
    }

    #[test]
    fn only_what_is_missing_is_fetched_and_a_true_file_is_kept() {
        let (src, m) = models();
        let dst = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dst.path().join("models")).unwrap();
        std::fs::write(dst.path().join("models/two.bin"), b"second").unwrap();
        let asked = std::sync::Mutex::new(Vec::new());
        let get = |url: &str| -> Result<Box<dyn Read>, String> {
            asked.lock().unwrap().push(url.to_string());
            let rel = url.trim_start_matches("https://example/");
            Ok(Box::new(std::fs::File::open(src.path().join(rel)).unwrap()) as Box<dyn Read>)
        };
        assert_eq!(fetch(&m, dst.path(), &get, &|_| {}).unwrap(), 1);
        assert_eq!(*asked.lock().unwrap(), ["https://example/models/a/one.bin"]);
        assert_eq!(std::fs::read(dst.path().join("models/a/one.bin")).unwrap(), b"first model");
        assert!(missing(&m, dst.path()).is_empty());
    }

    #[test]
    fn a_file_its_author_publishes_is_fetched_from_the_author() {
        let (src, mut m) = models();
        m.files[1].url = Some("https://author.example/two.bin".into());
        let dst = tempfile::tempdir().unwrap();
        let asked = std::sync::Mutex::new(Vec::new());
        let get = |url: &str| -> Result<Box<dyn Read>, String> {
            asked.lock().unwrap().push(url.to_string());
            let rel = if url.starts_with("https://author.example/") { "models/two.bin".to_string() } else { url.trim_start_matches("https://example/").to_string() };
            Ok(Box::new(std::fs::File::open(src.path().join(rel)).unwrap()) as Box<dyn Read>)
        };
        fetch(&m, dst.path(), &get, &|_| {}).unwrap();
        assert_eq!(*asked.lock().unwrap(), ["https://example/models/a/one.bin", "https://author.example/two.bin"]);
    }

    #[test]
    fn a_broken_download_is_refused_and_leaves_nothing() {
        let (_src, m) = models();
        let dst = tempfile::tempdir().unwrap();
        let get = |_: &str| -> Result<Box<dyn Read>, String> { Ok(Box::new(&b"forged!!!!!"[..]) as Box<dyn Read>) };
        let e = fetch(&m, dst.path(), &get, &|_| {}).unwrap_err();
        assert!(e.contains("models/a/one.bin") && e.contains("expected"), "{e}");
        assert!(!dst.path().join("models/a/one.bin").exists());
        assert!(!dst.path().join("models/a/one.bin.part").exists());
    }
}
