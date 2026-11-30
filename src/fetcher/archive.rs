use crate::{
    error,
    recipe::parser::{hex, https},
    util, Result,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn verify(path: &Path, expected: &str) -> Result<()> {
    hex(expected, 64)?;
    let actual = util::hash_file(path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(error(format!(
            "SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        )));
    }
    Ok(())
}
pub fn fetch(cache: &Path, url: &str, sha256: &str, mirrors: &[String]) -> Result<PathBuf> {
    https(url)?;
    hex(sha256, 64)?;
    let path = cache.join(format!("sha256-{}", sha256.to_lowercase()));
    let _lock = util::Lock::wait(&path.with_extension("lock"))?;
    if path.exists() {
        verify(&path, sha256)?;
        return Ok(path);
    }
    let temp = path.with_extension("tmp");
    let mut failures = Vec::new();
    for url in std::iter::once(url).chain(mirrors.iter().map(String::as_str)) {
        if let Err(e) = https(url) {
            eprintln!("Ignoring insecure source mirror {url}: {e}");
            continue;
        }
        let result = util::run(
            Command::new("curl")
                .args([
                    "--fail",
                    "--location",
                    "--silent",
                    "--show-error",
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--tlsv1.2",
                    "--connect-timeout",
                    "30",
                    "--max-time",
                    "3600",
                    "--retry",
                    "2",
                    "--output",
                ])
                .arg(&temp)
                .arg(url),
        )
        .and_then(|_| verify(&temp, sha256));
        match result {
            Ok(()) => {
                fs::rename(&temp, &path)?;
                return Ok(path);
            }
            Err(e) => {
                failures.push(e.to_string());
                let _ = fs::remove_file(&temp);
            }
        }
    }
    Err(error(format!(
        "all HTTPS sources failed: {}",
        failures.join("; ")
    )))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrupt_cache_rejected() {
        let path = std::env::temp_dir().join(format!("ru-linux-hash-{}", std::process::id()));
        fs::write(&path, "hello").unwrap();
        assert!(verify(&path, &"0".repeat(64)).is_err());
        assert!(verify(&path, &util::hash_bytes(b"hello").unwrap()).is_ok());
        fs::remove_file(path).unwrap();
    }
}
