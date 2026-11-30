use crate::{
    compiler,
    config::Config,
    error,
    fetcher::Fetcher,
    kernel,
    packager::{self, Packager},
    recipe::{self, get, list, optional, parser, string, Profile, Recipe},
    sandbox::{self, Sandbox},
    util, Result,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use toml::Value;

pub fn load(
    config: &Config,
) -> Result<(Vec<Recipe>, BTreeMap<String, Profile>, recipe::graph::Graph)> {
    let recipes = parser::recipes(&config.recipes)?;
    if recipes.is_empty() {
        return Err(error("no recipes found in base/, core/, desktop/"));
    }
    let profiles = parser::profiles(&config.recipes.join("profiles"))?;
    parser::validate_profiles(&recipes, &profiles)?;
    let graph = recipe::graph::Graph::new(&recipes)?;
    for r in &recipes {
        for phase in recipe::PHASES {
            let script = r.steps(phase, None)?.join("\n");
            util::run(Command::new("/bin/sh").args(["-n", "-c", &script]))?;
        }
        if let Some(variants) = get(&r.data, &["variants"]).and_then(Value::as_table) {
            for v in variants.values() {
                for phase in recipe::PHASES {
                    let script = r.steps(phase, Some(v))?.join("\n");
                    util::run(Command::new("/bin/sh").args(["-n", "-c", &script]))?;
                }
            }
        }
    }
    Ok((recipes, profiles, graph))
}
pub fn validate(config: &Config) -> Result<()> {
    let (recipes, profiles, graph) = load(config)?;
    println!(
        "Validated {} recipes, {} profiles; order: {}",
        recipes.len(),
        profiles.len(),
        graph
            .order(None)?
            .iter()
            .map(|&i| recipes[i].name())
            .collect::<Vec<_>>()
            .join(" -> ")
    );
    if !graph.external.is_empty() {
        println!(
            "Bootstrap rootfs must provide external dependencies: {}",
            graph.external.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    Ok(())
}
fn work_root(config: &Config) -> Result<util::Lock> {
    fs::create_dir_all(&config.work)?;
    let lock = util::Lock::acquire(&config.work.join(".builder.lock"))?;
    let marker = config.work.join(".ru-linux-builder");
    if !marker.exists() {
        if fs::read_dir(&config.work)?.any(|e| e.is_ok_and(|e| e.file_name() != ".builder.lock")) {
            return Err(error(
                "refusing to own an unmarked, nonempty work directory",
            ));
        }
        util::atomic_write(&marker, b"ru-linux-builder-work-v1\n")?;
    }
    if fs::read(&marker)? != b"ru-linux-builder-work-v1\n" {
        return Err(error("invalid work directory marker"));
    }
    Ok(lock)
}
pub fn clean(config: &Config) -> Result<()> {
    let _lock = work_root(config)?;
    for entry in fs::read_dir(&config.work)? {
        let entry = entry?;
        let n = entry.file_name();
        if n == ".builder.lock" || n == ".ru-linux-builder" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}
fn stage(
    config: &Config,
    recipe: &Recipe,
    profile: &Profile,
    variant: Option<&Value>,
    cached: &Path,
) -> Result<Sandbox> {
    let base = config.work.join(recipe.name());
    if base.exists() {
        fs::remove_dir_all(&base)?;
    }
    let work = base.join("build");
    for dir in ["out", "dest", "subpackages"] {
        fs::create_dir_all(work.join(dir))?;
    }
    let rootfs = base.join("rootfs");
    util::run(
        Command::new("cp")
            .args(["-Rp"])
            .arg(fs::canonicalize(&config.rootfs)?)
            .arg(&rootfs),
    )?;
    let files = recipe
        .path
        .parent()
        .ok_or_else(|| error("recipe path has no parent"))?
        .to_path_buf();
    let patches = config.recipes.join("patches").join(recipe.name());
    let patches = if patches.is_dir() {
        patches
    } else {
        let p = base.join("empty-patches");
        fs::create_dir_all(&p)?;
        p
    };
    let fetcher = Fetcher {
        cache: config.cache.join("sources"),
    };
    fetcher.checkout(cached, &work.join("source"))?;
    let sandbox = Sandbox {
        rootfs,
        work,
        files,
        patches,
        environment: sandbox::env::environment(profile, recipe, variant, config.jobs)?,
    };
    sandbox.validate()?;
    if cached.is_file() {
        sandbox.unpack()?;
    }
    Ok(sandbox)
}
fn install_deps(
    config: &Config,
    recipe: &Recipe,
    sandbox: &Sandbox,
    available: &[PathBuf],
) -> Result<()> {
    let mut deps = list(&recipe.data, &["dependencies", "build"])?;
    deps.extend(list(&recipe.data, &["dependencies", "runtime"])?);
    deps.sort();
    deps.dedup();
    if deps.is_empty() {
        return Ok(());
    }
    // Explicit local artifacts and installed bootstrap packages only: no host libs, no hidden network.
    util::run(
        Command::new("unshare")
            .args(["--user", "--map-root-user"])
            .arg(&config.apk)
            .arg("--root")
            .arg(&sandbox.rootfs)
            .args([
                "--allow-untrusted",
                "--no-network",
                "--no-scripts",
                "--initdb",
                "add",
            ])
            .args(&deps)
            .args(available),
    )
}
fn fingerprint(
    config: &Config,
    recipe: &Recipe,
    profile: &Profile,
    variant: Option<&str>,
    root_hash: &str,
    dependency_hashes: &[String],
) -> Result<String> {
    let local = util::hash_tree(recipe.path.parent().ok_or_else(|| error("recipe parent"))?)?;
    let patches = util::hash_tree(&config.recipes.join("patches").join(recipe.name()))?;
    let engine = util::hash_file(&std::env::current_exe()?)?;
    let apk_version = util::output(Command::new(&config.apk).arg("--version"))?;
    let signing_key = config
        .sign_key
        .as_ref()
        .map(|p| util::hash_file(p))
        .transpose()?
        .unwrap_or_default();
    let key = format!(
        "builder-v2\0{engine}\0{apk_version}\0{signing_key}\0{local}\0{patches}\0{}\0{}\0{root_hash}\0{}",
        profile.data,
        variant.unwrap_or(""),
        dependency_hashes.join("\0")
    );
    util::hash_bytes(key.as_bytes())
}
fn cached_artifacts(config: &Config, stamp: &Path) -> Result<Option<Vec<PathBuf>>> {
    if !stamp.is_file() {
        return Ok(None);
    }
    let data = parser::read(stamp)?;
    let mut paths = Vec::new();
    for (name, digest) in recipe::table(&data, &["artifacts"])? {
        util::relative(name)?;
        let path = config.output.join(name);
        if !path.is_file()
            || util::hash_file(&path)?
                != digest
                    .as_str()
                    .ok_or_else(|| error("invalid artifact stamp"))?
        {
            return Ok(None);
        }
        paths.push(path);
    }
    if paths.is_empty() {
        return Ok(None);
    }
    Ok(Some(paths))
}
fn stamp(path: &Path, artifacts: &[PathBuf]) -> Result<()> {
    let mut table = toml::value::Table::new();
    for artifact in artifacts {
        table.insert(
            artifact
                .file_name()
                .ok_or_else(|| error("artifact filename"))?
                .to_string_lossy()
                .into(),
            Value::String(util::hash_file(artifact)?),
        );
    }
    let mut root = toml::value::Table::new();
    root.insert("artifacts".into(), Value::Table(table));
    util::atomic_write(path, toml::to_string(&root)?.as_bytes())
}
/// Bounded source workers; compilation remains topological and gets the entire JOBS budget.
fn prefetch(
    config: &Config,
    recipes: &[Recipe],
    order: &[usize],
) -> Result<BTreeMap<usize, PathBuf>> {
    fs::create_dir_all(config.cache.join("sources"))?;
    std::thread::scope(|scope| {
        let mut all = BTreeMap::new();
        for chunk in order.chunks(config.jobs.min(8)) {
            let handles: Vec<_> = chunk
                .iter()
                .map(|&i| {
                    scope.spawn(move || -> Result<_> {
                        Ok((
                            i,
                            Fetcher {
                                cache: config.cache.join("sources"),
                            }
                            .fetch(&recipes[i])?,
                        ))
                    })
                })
                .collect();
            for handle in handles {
                let (i, p) = handle
                    .join()
                    .map_err(|_| error("source worker panicked"))??;
                all.insert(i, p);
            }
        }
        Ok(all)
    })
}
fn selected_variant<'a>(
    recipe: &'a Recipe,
    alias: &str,
    requested: Option<&str>,
) -> Result<Option<(String, &'a Value)>> {
    let implicit = get(&recipe.data, &["variants"])
        .and_then(Value::as_table)
        .and_then(|vs| {
            vs.iter()
                .find(|(_, v)| recipe.package_name(Some(v)) == alias && alias != recipe.name())
                .map(|(n, _)| n.as_str())
        })
        .or_else(|| optional(&recipe.data, &["subpackages", alias, "variant"]));
    if let (Some(wanted), Some(implied)) = (requested, implicit) {
        if wanted != implied {
            return Err(error(format!(
                "{alias} requires variant {implied}, not {wanted}"
            )));
        }
    }
    recipe.variant(requested.or(implicit))
}
/// Resolve aliases to an owner+variant before any source fetch. Conflicting variants fail explicitly.
fn plan_variants(
    recipes: &[Recipe],
    graph: &recipe::graph::Graph,
    target: &str,
    requested: Option<&str>,
) -> Result<BTreeMap<usize, Option<String>>> {
    let root = *graph
        .providers
        .get(target)
        .ok_or_else(|| error("unknown target"))?;
    let mut selections = BTreeMap::new();
    selections.insert(
        root,
        selected_variant(&recipes[root], target, requested)?.map(|(n, _)| n),
    );
    let mut pending = vec![root];
    while let Some(i) = pending.pop() {
        let r = &recipes[i];
        for dep in list(&r.data, &["dependencies", "build"])?
            .into_iter()
            .chain(list(&r.data, &["dependencies", "runtime"])?)
        {
            let Some(&owner) = graph.providers.get(&dep) else {
                continue;
            };
            let selected = selected_variant(&recipes[owner], &dep, None)?.map(|(n, _)| n);
            if let Some(existing) = selections.get(&owner) {
                if existing != &selected {
                    return Err(error(format!(
                        "incompatible variants required for {}: {existing:?} and {selected:?}",
                        recipes[owner].name()
                    )));
                }
            } else {
                selections.insert(owner, selected);
                pending.push(owner);
            }
        }
    }
    for (&i, name) in &selections {
        if recipes[i]
            .variant(name.as_deref())?
            .and_then(|(_, v)| get(v, &["local_build"]))
            .and_then(Value::as_bool)
            == Some(true)
        {
            return Err(error(
                "local variants cannot enter the server repository; use build-native-kernel",
            ));
        }
    }
    Ok(selections)
}
pub fn build(
    config: &Config,
    target: &str,
    requested_variant: Option<&str>,
    force: bool,
) -> Result<()> {
    let _work = work_root(config)?;
    fs::create_dir_all(&config.output)?;
    let _repo = util::Lock::acquire(&config.output.join(".builder.lock"))?;
    let (recipes, profiles, graph) = load(config)?;
    let order = graph.order(Some(target))?;
    let selections = plan_variants(&recipes, &graph, target, requested_variant)?;
    if !config.rootfs.is_dir() {
        return Err(error(
            "provision the configured toolchain rootfs before building",
        ));
    }
    util::output(Command::new(&config.apk).arg("--version"))?;
    let sources = prefetch(config, &recipes, &order)?;
    let root_hash = util::hash_tree(&config.rootfs)?;
    let mut built: BTreeMap<usize, String> = BTreeMap::new();
    let mut available = Vec::new();
    let packager = Packager {
        apk: config.apk.clone(),
        output: config.output.clone(),
        sign_key: config.sign_key.clone(),
    };
    for &i in &order {
        let r = &recipes[i];
        let variant = r.variant(selections[&i].as_deref())?;
        let value = variant.as_ref().map(|(_, v)| *v);
        let profile_name = value
            .and_then(|v| optional(v, &["profile"]))
            .unwrap_or(string(&r.data, &["build", "profile"])?);
        let profile = profiles
            .get(profile_name)
            .ok_or_else(|| error("missing profile"))?;
        let deps: Vec<_> = graph.edges[i]
            .iter()
            .map(|d| {
                built
                    .get(d)
                    .cloned()
                    .ok_or_else(|| error("dependency fingerprint missing"))
            })
            .collect::<Result<_>>()?;
        let key = fingerprint(
            config,
            r,
            profile,
            variant.as_ref().map(|(n, _)| n.as_str()),
            &root_hash,
            &deps,
        )?;
        let record = config
            .cache
            .join("build")
            .join(r.name())
            .join(format!("{key}.toml"));
        if !force {
            if let Some(paths) = cached_artifacts(config, &record)? {
                println!("Cached {} ({key})", r.name());
                available.extend(paths);
                built.insert(i, key);
                continue;
            }
        }
        let sandbox = stage(config, r, profile, value, &sources[&i])?;
        install_deps(config, r, &sandbox, &available)?;
        compiler::compile(&sandbox, r, profile, value)?;
        let paths = packager.package(
            r,
            variant.as_ref().map(|(n, v)| (n.as_str(), *v)),
            &sandbox.work.join("dest"),
            &sandbox.work.join("subpackages"),
        )?;
        // A successful stamp is written only after package and full repository index publication.
        packager::index::generate(&packager)?;
        stamp(&record, &paths)?;
        available.extend(paths);
        built.insert(i, key);
    }
    packager::index::generate(&packager)?;
    Ok(())
}
pub fn native(config: &Config, base_config: &Path, system_root: &Path) -> Result<()> {
    let _work = work_root(config)?;
    let (recipes, profiles, _) = load(config)?;
    let r = recipes
        .iter()
        .find(|r| r.name() == "linux")
        .ok_or_else(|| error("linux recipe not found"))?;
    if string(&r.data, &["source", "git"])?.trim_end_matches(".git")
        != "https://github.com/ru-linux/linux"
    {
        return Err(error(
            "native kernels must come from the pinned ru-linux/linux fork",
        ));
    }
    let (_, v) = r
        .variant(Some("native"))?
        .ok_or_else(|| error("linux.native variant missing"))?;
    let p = profiles
        .get("native")
        .ok_or_else(|| error("native profile missing"))?;
    let cached = Fetcher {
        cache: config.cache.join("sources"),
    }
    .fetch(r)?;
    let sandbox = stage(config, r, p, Some(v), &cached)?;
    install_deps(config, r, &sandbox, &[])?;
    kernel::build_native(&sandbox, base_config, system_root)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_requires_ownership() {
        let root = std::env::temp_dir().join(format!("builder-clean-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("precious"), "data").unwrap();
        let c = Config {
            recipes: "none".into(),
            cache: "none".into(),
            work: root.clone(),
            output: "none".into(),
            rootfs: "none".into(),
            apk: "apk".into(),
            jobs: 1,
            sign_key: None,
        };
        assert!(clean(&c).is_err());
        assert!(root.join("precious").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn alias_variant_requirements_are_checked_before_source_fetch() {
        let r = parser::parse(
            include_str!("../tests/fixtures/recipes/base/hello/recipe.toml"),
            "r".into(),
        )
        .unwrap();
        let recipes = vec![r];
        let g = recipe::graph::Graph::new(&recipes).unwrap();
        let p = plan_variants(&recipes, &g, "hello-test", None).unwrap();
        assert_eq!(p[&0].as_deref(), Some("test"));
        assert!(plan_variants(&recipes, &g, "hello-test", Some("missing")).is_err());
        let mut local = recipes[0].clone();
        local.data["variants"]["test"]
            .as_table_mut()
            .unwrap()
            .insert("local_build".into(), Value::Boolean(true));
        let g = recipe::graph::Graph::new(&[local.clone()]).unwrap();
        assert!(plan_variants(&[local], &g, "hello-test", None).is_err());
    }
}
