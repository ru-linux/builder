use crate::{error, recipe::parser::hex, util, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn validate(url: &str, commit: &str) -> Result<()> {
    let name = url
        .strip_prefix("https://github.com/ru-linux/")
        .ok_or_else(|| error("only HTTPS ru-linux Git forks are permitted"))?;
    util::name(name.trim_end_matches(".git"))?;
    hex(commit, 40)
}
pub fn fetch(cache: &Path, url: &str, commit: &str) -> Result<PathBuf> {
    validate(url, commit)?;
    let key = util::hash_bytes(format!("{url}\0{commit}").as_bytes())?;
    let path = cache.join(format!("git-{key}"));
    let _lock = util::Lock::wait(&cache.join(format!("git-{key}.lock")))?;
    if path.exists() {
        let actual = util::output(
            Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(["rev-parse", "HEAD"]),
        )?;
        if !actual.eq_ignore_ascii_case(commit) {
            return Err(error("cached Git checkout does not match pinned commit"));
        }
        util::run(
            Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(["reset", "--hard", commit]),
        )?;
        util::run(
            Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(["clean", "-ffdqx"]),
        )?;
        return Ok(path);
    }
    let temp = cache.join(format!("git-{key}.tmp"));
    if temp.exists() {
        fs::remove_dir_all(&temp)?;
    }
    let result = (|| {
        util::run(Command::new("git").arg("init").arg(&temp))?;
        util::run(
            Command::new("git")
                .arg("-C")
                .arg(&temp)
                .args(["remote", "add", "origin", url]),
        )?;
        util::run(Command::new("git").arg("-C").arg(&temp).args([
            "-c",
            "protocol.file.allow=never",
            "fetch",
            "--depth=1",
            "--no-tags",
            "origin",
            commit,
        ]))?;
        util::run(Command::new("git").arg("-C").arg(&temp).args([
            "-c",
            "core.hooksPath=/dev/null",
            "checkout",
            "--detach",
            commit,
        ]))?;
        let actual = util::output(
            Command::new("git")
                .arg("-C")
                .arg(&temp)
                .args(["rev-parse", "HEAD"]),
        )?;
        if !actual.eq_ignore_ascii_case(commit) {
            return Err(error("checkout is not the pinned commit"));
        }
        fs::rename(&temp, &path)?;
        Ok(path)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(temp);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_pins_and_origin() {
        let pin = "a".repeat(40);
        assert!(validate("https://github.com/ru-linux/linux", &pin).is_ok());
        for url in [
            "https://github.com/upstream/linux",
            "https://github.com/ru-linux/linux/../../other",
            "file:///tmp/repo",
            "https://github.com/ru-linux/",
        ] {
            assert!(validate(url, &pin).is_err());
        }
        for pin in ["main", "v7.4", &"a".repeat(39), &"g".repeat(40)] {
            assert!(validate("https://github.com/ru-linux/linux", pin).is_err());
        }
    }
}
