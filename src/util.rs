use crate::{error, Result};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path},
    process::{Command, Stdio},
};

pub fn run(command: &mut Command) -> Result<()> {
    let description = format!("{command:?}");
    let status = command
        .status()
        .map_err(|e| error(format!("{description}: {e}")))?;
    if !status.success() {
        return Err(error(format!("{description}: {status}")));
    }
    Ok(())
}
pub fn output(command: &mut Command) -> Result<String> {
    let data = command.output()?;
    if !data.status.success() {
        return Err(error(format!(
            "{command:?}: {}: {}",
            data.status,
            String::from_utf8_lossy(&data.stderr)
        )));
    }
    Ok(String::from_utf8(data.stdout)?.trim().to_owned())
}
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
pub fn relative(path: &str) -> Result<()> {
    if path.is_empty()
        || Path::new(path)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(error(format!("unsafe relative path: {path}")));
    }
    Ok(())
}
pub fn name(s: &str) -> Result<()> {
    if s.is_empty()
        || !s.as_bytes()[0].is_ascii_alphanumeric()
        || !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+._-".contains(&b))
    {
        return Err(error(format!("invalid name: {s}")));
    }
    Ok(())
}
/// Atomic replacement on the same filesystem; callers serialize multi-file transactions.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| error("missing parent directory"))?;
    fs::create_dir_all(parent)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = File::options().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
/// OpenSSL owns the cryptographic primitive; stream bounded-size buffers instead of loading archives.
pub fn hash_readers(readers: &mut [&mut dyn Read]) -> Result<String> {
    let mut child = Command::new("openssl")
        .args(["dgst", "-sha256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let result = (|| -> Result<()> {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| error("digest stdin missing"))?;
        let mut buffer = [0_u8; 65536];
        for reader in readers.iter_mut() {
            loop {
                let n = reader.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                stdin.write_all(&buffer[..n])?;
            }
        }
        Ok(())
    })();
    let data = child.wait_with_output()?;
    result?;
    if !data.status.success() {
        return Err(error("openssl SHA-256 failed"));
    }
    let text = String::from_utf8(data.stdout)?;
    let hash = text
        .split_whitespace()
        .last()
        .ok_or_else(|| error("missing SHA-256"))?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error("invalid openssl digest"));
    }
    Ok(hash.to_owned())
}
pub fn hash_file(path: &Path) -> Result<String> {
    hash_readers(&mut [&mut File::open(path)?])
}
pub fn hash_bytes(bytes: &[u8]) -> Result<String> {
    hash_readers(&mut [&mut &*bytes])
}

/// Sorted, non-following tree traversal for cache fingerprints and staging.
pub fn files(root: &Path) -> Result<Vec<std::path::PathBuf>> {
    fn walk(root: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
        let mut entries = fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), out)?;
            } else {
                out.push(entry.path());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    if root.exists() {
        walk(root, &mut out)?;
    }
    Ok(out)
}
/// Process lock: a crash releases flock automatically; no stale lock directories.
pub struct Lock(std::process::Child);
impl Lock {
    pub fn acquire(path: &Path) -> Result<Self> {
        Self::open(path, false)
    }
    pub fn wait(path: &Path) -> Result<Self> {
        Self::open(path, true)
    }
    fn open(path: &Path, wait: bool) -> Result<Self> {
        fs::create_dir_all(path.parent().ok_or_else(|| error("lock has no parent"))?)?;
        let mut child = Command::new("flock")
            .arg(if wait { "-x" } else { "-n" })
            .arg(path)
            .args(["/bin/sh", "-c", "printf 'locked\\n'; cat >/dev/null"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        use std::io::BufRead;
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().ok_or_else(|| error("lock stdout"))?)
            .read_line(&mut line)?;
        if line != "locked\n" {
            let _ = child.wait();
            return Err(error(format!("resource locked: {}", path.display())));
        }
        Ok(Self(child))
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

/// Hash a tree with explicit framing (type, path, mode, length, data), without following symlinks.
pub fn hash_tree(root: &Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    struct TreeReader {
        root: std::path::PathBuf,
        paths: std::vec::IntoIter<std::path::PathBuf>,
        header: std::io::Cursor<Vec<u8>>,
        file: Option<File>,
    }
    impl Read for TreeReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            loop {
                let n = self.header.read(buffer)?;
                if n > 0 {
                    return Ok(n);
                }
                if let Some(file) = &mut self.file {
                    let n = file.read(buffer)?;
                    if n > 0 {
                        return Ok(n);
                    }
                    self.file = None;
                }
                let Some(path) = self.paths.next() else {
                    return Ok(0);
                };
                let metadata = fs::symlink_metadata(&path)?;
                let rel = path
                    .strip_prefix(&self.root)
                    .map_err(std::io::Error::other)?
                    .as_os_str()
                    .as_encoded_bytes();
                let mut header = format!(
                    "{}:{}:{}:",
                    rel.len(),
                    metadata.permissions().mode(),
                    metadata.len()
                )
                .into_bytes();
                header.extend_from_slice(rel);
                if metadata.file_type().is_symlink() {
                    header.push(b'L');
                    header.extend_from_slice(fs::read_link(&path)?.as_os_str().as_encoded_bytes());
                } else if metadata.is_file() {
                    header.push(b'F');
                    self.file = Some(File::open(path)?);
                } else {
                    return Err(std::io::Error::other("unsupported fingerprint file type"));
                }
                self.header = std::io::Cursor::new(header);
            }
        }
    }
    let mut paths = files(root)?;
    paths.retain(|p| !p.components().any(|c| c.as_os_str() == ".git"));
    let mut reader = TreeReader {
        root: root.into(),
        paths: paths.into_iter(),
        header: std::io::Cursor::new(Vec::new()),
        file: None,
    };
    hash_readers(&mut [&mut reader])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_quote() {
        assert!(relative("../etc").is_err());
        assert!(relative("/etc").is_err());
        assert!(name("../bad").is_err());
        assert_eq!(quote("a'b"), "'a'\\''b'");
    }
    #[test]
    fn sha256_vector() {
        assert_eq!(
            hash_bytes(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
