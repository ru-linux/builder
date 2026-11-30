pub mod index;
use crate::{
    error,
    recipe::{get, list, optional, string, Recipe},
    util, Result,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use toml::Value;

pub struct Packager {
    pub apk: PathBuf,
    pub output: PathBuf,
    pub sign_key: Option<PathBuf>,
}
impl Packager {
    pub fn package(
        &self,
        recipe: &Recipe,
        variant: Option<(&str, &Value)>,
        dest: &Path,
        staging: &Path,
    ) -> Result<Vec<PathBuf>> {
        fs::create_dir_all(&self.output)?;
        let mut artifacts = Vec::new();
        if let Some(subs) = get(&recipe.data, &["subpackages"]).and_then(Value::as_table) {
            for (name, sub) in subs {
                if let Some(required) = optional(sub, &["variant"]) {
                    if variant.map(|(n, _)| n) != Some(required) {
                        continue;
                    }
                }
                let root = staging.join(name);
                fs::create_dir_all(&root)?;
                for path in list(sub, &["files"])? {
                    move_path(dest, &root, &path)?;
                }
                let description = optional(sub, &["description"])
                    .unwrap_or(string(&recipe.data, &["package", "description"])?);
                artifacts.push(self.create(recipe, name, description, &root, false)?);
            }
        }
        let name = recipe.package_name(variant.map(|(_, v)| v));
        artifacts.push(self.create(
            recipe,
            &name,
            string(&recipe.data, &["package", "description"])?,
            dest,
            true,
        )?);
        Ok(artifacts)
    }
    pub fn create(
        &self,
        recipe: &Recipe,
        name: &str,
        description: &str,
        dest: &Path,
        main: bool,
    ) -> Result<PathBuf> {
        util::name(name)?;
        let version = format!(
            "{}-r{}",
            string(&recipe.data, &["package", "version"])?,
            get(&recipe.data, &["package", "release"])
                .and_then(Value::as_integer)
                .ok_or_else(|| error("missing release"))?
        );
        let final_path = self.output.join(format!("{name}-{version}.apk"));
        let temp = final_path.with_extension("apk.tmp");
        let mut cmd = Command::new("unshare");
        cmd.args(["--user", "--map-root-user"])
            .arg(&self.apk)
            .args([
                "mkpkg",
                "--compression",
                "zstd:3",
                "--compat",
                "3.0.0_pre3",
                "--files",
            ])
            .arg(dest)
            .arg("--output")
            .arg(&temp);
        for (key, value) in [
            ("name", name.to_owned()),
            ("version", version.clone()),
            ("arch", "x86_64".into()),
            ("description", description.into()),
            (
                "license",
                string(&recipe.data, &["package", "license"])?.into(),
            ),
            ("origin", recipe.name().into()),
            ("build-time", "0".into()),
        ] {
            cmd.arg("--info").arg(format!("{key}:{value}"));
        }
        if let Some(url) = optional(&recipe.data, &["package", "homepage"]) {
            cmd.arg("--info").arg(format!("url:{url}"));
        }
        if main {
            let deps = list(&recipe.data, &["dependencies", "runtime"])?;
            if !deps.is_empty() {
                cmd.arg("--info").arg(format!("depends:{}", deps.join(" ")));
            }
            let aliases = list(&recipe.data, &["package", "provides"])?;
            if !aliases.is_empty() {
                cmd.arg("--info").arg(format!(
                    "provides:{}",
                    aliases
                        .iter()
                        .map(|a| format!("{a}={version}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
            }
        }
        if let Some(key) = &self.sign_key {
            cmd.arg("--sign-key").arg(key);
        }
        if let Err(e) = util::run(&mut cmd).and_then(|_| {
            util::run(
                Command::new(&self.apk)
                    .args(["verify", "--allow-untrusted"])
                    .arg(&temp),
            )
        }) {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        fs::File::open(&temp)?.sync_all()?;
        fs::rename(&temp, &final_path)?;
        Ok(final_path)
    }
}
/// Move only literal paths from DESTDIR; never traverse a symlink parent or match host files.
fn move_path(from: &Path, to: &Path, relative: &str) -> Result<()> {
    util::relative(relative)?;
    let rel = Path::new(relative);
    let mut parent = rel.parent();
    while let Some(p) = parent {
        if !p.as_os_str().is_empty() && fs::symlink_metadata(from.join(p))?.file_type().is_symlink()
        {
            return Err(error(format!(
                "subpackage path traverses symlink: {relative}"
            )));
        }
        parent = p.parent();
    }
    let target = to.join(relative);
    fs::create_dir_all(
        target
            .parent()
            .ok_or_else(|| error("missing subpackage parent"))?,
    )?;
    fs::rename(from.join(relative), target)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subpackage_escape_rejected() {
        assert!(move_path(Path::new("/missing"), Path::new("/missing"), "../etc").is_err());
        assert!(move_path(Path::new("/missing"), Path::new("/missing"), "/etc").is_err());
    }

    #[test]
    fn subpackage_symlink_parent_cannot_escape_destdir() {
        let dir = std::env::temp_dir().join(format!("builder-split-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let from = dir.join("from");
        let to = dir.join("to");
        fs::create_dir(&from).unwrap();
        fs::write(dir.join("precious"), "keep").unwrap();
        std::os::unix::fs::symlink(&dir, from.join("usr")).unwrap();
        assert!(move_path(&from, &to, "usr/precious").is_err());
        assert_eq!(fs::read_to_string(dir.join("precious")).unwrap(), "keep");
        fs::remove_dir_all(dir).unwrap();
    }
}
