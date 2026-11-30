pub mod archive;
pub mod git;
use crate::{
    recipe::{get, string, Recipe},
    util, Result,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub struct Fetcher {
    pub cache: PathBuf,
}
impl Fetcher {
    pub fn fetch(&self, recipe: &Recipe) -> Result<PathBuf> {
        fs::create_dir_all(&self.cache)?;
        let source = get(&recipe.data, &["source"]).expect("validated source");
        if let Some(url) = source.get("git").and_then(toml::Value::as_str) {
            git::fetch(&self.cache, url, string(source, &["commit"])?)
        } else {
            archive::fetch(
                &self.cache,
                string(source, &["url"])?,
                string(source, &["sha256"])?,
                &crate::recipe::list(source, &["mirrors"])?,
            )
        }
    }
    pub fn checkout(&self, cached: &Path, dest: &Path) -> Result<()> {
        if dest.exists() {
            return Err(crate::error(format!(
                "source destination already exists: {}",
                dest.display()
            )));
        }
        if cached.is_dir() {
            util::run(
                Command::new("git")
                    .args(["clone", "--no-hardlinks", "--no-checkout"])
                    .arg(cached)
                    .arg(dest),
            )?;
            let commit = util::output(
                Command::new("git")
                    .arg("-C")
                    .arg(cached)
                    .args(["rev-parse", "HEAD"]),
            )?;
            util::run(
                Command::new("git")
                    .arg("-C")
                    .arg(dest)
                    .args(["checkout", "--detach", &commit]),
            )?;
        } else {
            // Extraction is performed inside Sandbox, never by host tar on untrusted input.
            fs::create_dir_all(dest)?;
            fs::copy(cached, dest.join(".source-archive"))?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_source_overwrite() {
        let f = Fetcher {
            cache: PathBuf::new(),
        };
        assert!(f.checkout(Path::new("missing"), Path::new("src")).is_err());
    }
}
