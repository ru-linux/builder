use super::*;

/// apk-tools owns the ADB wire format and checksums. Never write a hand-crafted tar impostor.
pub fn generate(packager: &Packager) -> Result<PathBuf> {
    fs::create_dir_all(&packager.output)?;
    let mut packages = fs::read_dir(&packager.output)?
        .map(|e| Ok(e?.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    packages.retain(|p| p.extension().is_some_and(|s| s == "apk"));
    packages.sort();
    if packages.is_empty() {
        return Err(error("cannot index an empty package repository"));
    }
    let path = packager.output.join("Packages.adb");
    let temp = path.with_extension("adb.tmp");
    let mut cmd = Command::new(&packager.apk);
    cmd.args([
        "mkndx",
        "--allow-untrusted",
        "--compression",
        "zstd:3",
        "--output",
    ])
    .arg(&temp)
    .args(&packages);
    if let Some(key) = &packager.sign_key {
        cmd.arg("--sign-key").arg(key);
    }
    let result = util::run(&mut cmd).and_then(|_| {
        if fs::metadata(&temp)?.len() < 4 {
            return Err(error("apk generated an empty index"));
        }
        fs::File::open(&temp)?.sync_all()?;
        fs::rename(&temp, &path)?;
        fs::File::open(&packager.output)?.sync_all()?;
        Ok(path)
    });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_repository_is_not_an_index() {
        let p = Packager {
            apk: "/nonexistent-apk".into(),
            output: std::env::temp_dir().join(format!("ru-linux-index-{}", std::process::id())),
            sign_key: None,
        };
        assert!(generate(&p).is_err());
        fs::remove_dir(p.output).unwrap();
    }
}
