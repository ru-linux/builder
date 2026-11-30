use crate::{
    error,
    recipe::{get, optional, parser},
    Result,
};
use clap::ArgMatches;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Config {
    pub recipes: PathBuf,
    pub cache: PathBuf,
    pub work: PathBuf,
    pub output: PathBuf,
    pub rootfs: PathBuf,
    pub apk: PathBuf,
    pub jobs: usize,
    pub sign_key: Option<PathBuf>,
}
impl Config {
    pub fn load(args: &ArgMatches) -> Result<Self> {
        let config = Path::new(args.get_one::<String>("config").expect("default config"));
        let data = if config.is_file() {
            parser::read(config)?
        } else if config != Path::new("builder.toml") {
            return Err(error(format!(
                "configuration does not exist: {}",
                config.display()
            )));
        } else {
            toml::Value::Table(Default::default())
        };
        parser::keys(
            &data,
            &[
                "recipes", "cache", "work", "output", "rootfs", "apk", "jobs", "sign_key",
            ],
            "builder config",
        )?;
        for key in [
            "recipes", "cache", "work", "output", "rootfs", "apk", "sign_key",
        ] {
            if let Some(v) = data.get(key) {
                if v.as_str().filter(|s| !s.is_empty()).is_none() {
                    return Err(error(format!(
                        "builder.{key}: expected nonempty path string"
                    )));
                }
            }
        }
        if let Some(jobs) = data.get("jobs") {
            if jobs.as_integer().filter(|&n| n > 0).is_none() {
                return Err(error("builder.jobs: expected positive integer"));
            }
        }
        let cwd = std::env::current_dir()?;
        let resolve = |p: &str| -> Result<PathBuf> {
            let p = Path::new(p);
            if p.components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err(error("config paths must not contain '..'"));
            }
            Ok(if p.is_absolute() {
                p.to_owned()
            } else {
                cwd.join(p)
            })
        };
        let path = |key: &str, default: &str| {
            resolve(
                args.get_one::<String>(key)
                    .map(String::as_str)
                    .or_else(|| optional(&data, &[key]))
                    .unwrap_or(default),
            )
        };
        let jobs = args
            .get_one::<usize>("jobs")
            .copied()
            .or_else(|| {
                get(&data, &["jobs"])
                    .and_then(toml::Value::as_integer)
                    .and_then(|n| usize::try_from(n).ok())
            })
            .unwrap_or(std::thread::available_parallelism()?.get());
        if jobs == 0 {
            return Err(error("jobs must be positive"));
        }
        let apk = args
            .get_one::<String>("apk")
            .map(String::as_str)
            .or_else(|| optional(&data, &["apk"]))
            .unwrap_or("apk");
        let cfg = Self {
            recipes: path("recipes", "recipes")?,
            cache: path("cache", "cache")?,
            work: path("work", "work")?,
            output: path("output", "repository")?,
            rootfs: path("rootfs", "rootfs")?,
            apk: if apk.contains('/') {
                resolve(apk)?
            } else {
                PathBuf::from(apk)
            },
            jobs,
            sign_key: optional(&data, &["sign_key"]).map(resolve).transpose()?,
        };
        let dirs = [
            &cfg.recipes,
            &cfg.cache,
            &cfg.work,
            &cfg.output,
            &cfg.rootfs,
        ];
        for (i, a) in dirs.iter().enumerate() {
            let a = normalized(a)?;
            if a == Path::new("/") || a == cwd {
                return Err(error("storage paths must not be / or repository root"));
            }
            for b in &dirs[i + 1..] {
                let b = normalized(b)?;
                if a.starts_with(&b) || b.starts_with(&a) {
                    return Err(error(
                        "recipes/cache/work/output/rootfs paths must not overlap",
                    ));
                }
            }
        }
        Ok(cfg)
    }
}
fn normalized(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return Ok(fs::canonicalize(path)?);
    }
    let parent = path.parent().ok_or_else(|| error("invalid root path"))?;
    Ok(normalized(parent)?.join(path.file_name().ok_or_else(|| error("invalid filename"))?))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_zero_jobs_and_dangerous_paths() {
        for args in [
            vec!["builder", "--jobs", "0", "validate"],
            vec!["builder", "--work", "/", "validate"],
            vec![
                "builder",
                "--cache",
                "cache",
                "--work",
                "cache/sub",
                "validate",
            ],
        ] {
            let m = crate::cli::command().try_get_matches_from(args).unwrap();
            assert!(Config::load(&m).is_err());
        }
    }
}
