use super::*;
use crate::util;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub fn keys(v: &Value, allowed: &[&str], label: &str) -> Result<()> {
    for key in v
        .as_table()
        .ok_or_else(|| error(format!("{label}: expected table")))?
        .keys()
    {
        if !allowed.contains(&key.as_str()) {
            return Err(error(format!("{label}: unknown key {key}")));
        }
    }
    Ok(())
}
fn strings(v: &Value, names: &[&str], label: &str) -> Result<()> {
    for name in names {
        if let Some(value) = v.get(*name) {
            if value.as_str().is_none() {
                return Err(error(format!("{label}.{name}: expected string")));
            }
        }
    }
    Ok(())
}
fn boolean(v: &Value, name: &str) -> Result<()> {
    if let Some(value) = v.get(name) {
        if value.as_bool().is_none() {
            return Err(error(format!("{name}: expected boolean")));
        }
    }
    Ok(())
}
pub fn read(path: &Path) -> Result<Value> {
    fs::read_to_string(path)?
        .parse()
        .map_err(|e| error(format!("{}: {e}", path.display())))
}
pub fn parse(text: &str, path: PathBuf) -> Result<Recipe> {
    let data: Value = text.parse()?;
    keys(
        &data,
        &[
            "package",
            "source",
            "dependencies",
            "build",
            "variants",
            "subpackages",
        ],
        "recipe",
    )?;
    let package = get(&data, &["package"]).ok_or_else(|| error("missing package"))?;
    keys(
        package,
        &[
            "name",
            "version",
            "release",
            "description",
            "license",
            "group",
            "homepage",
            "provides",
        ],
        "package",
    )?;
    strings(package, &["group", "homepage"], "package")?;
    for key in ["name", "version", "description", "license"] {
        string(&data, &["package", key])?;
    }
    util::name(string(&data, &["package", "name"])?)?;
    util::name(string(&data, &["package", "version"])?)?;
    if get(&data, &["package", "release"])
        .and_then(Value::as_integer)
        .filter(|n| *n >= 0)
        .is_none()
    {
        return Err(error("package.release must be a nonnegative integer"));
    }
    for alias in list(&data, &["package", "provides"])? {
        util::name(&alias)?;
    }
    let source = get(&data, &["source"]).ok_or_else(|| error("missing source"))?;
    if source.get("git").is_some() {
        keys(source, &["git", "branch", "commit", "shallow"], "source")?;
        let url = string(source, &["git"])?;
        let repo = url
            .strip_prefix("https://github.com/ru-linux/")
            .ok_or_else(|| error("git source must be a ru-linux fork"))?;
        util::name(repo.trim_end_matches(".git"))?;
        hex(string(source, &["commit"])?, 40)?;
        strings(source, &["branch"], "source")?;
        boolean(source, "shallow")?;
    } else {
        keys(source, &["url", "sha256", "mirrors"], "source")?;
        https(string(source, &["url"])?)?;
        hex(string(source, &["sha256"])?, 64)?;
        list(source, &["mirrors"])?; // Legacy mirrors are accepted as metadata but only HTTPS is fetched.
    }
    if let Some(v) = data.get("dependencies") {
        keys(v, &["build", "runtime"], "dependencies")?;
        for kind in ["build", "runtime"] {
            for dep in list(v, &[kind])? {
                util::name(&dep)?;
            }
        }
    }
    let build = get(&data, &["build"]).ok_or_else(|| error("missing build"))?;
    keys(
        build,
        &[
            "system",
            "profile",
            "toolchain",
            "options",
            "flags_disable",
            "flags",
            "out_of_tree",
            "prepare_network",
            "default_variant",
            "prepare",
            "configure",
            "build",
            "check",
            "install",
        ],
        "build",
    )?;
    if !["cmake", "meson", "autotools", "make", "cargo", "custom"]
        .contains(&string(build, &["system"])?)
    {
        return Err(error("unsupported build system"));
    }
    util::name(string(build, &["profile"])?)?;
    strings(build, &["toolchain", "default_variant"], "build")?;
    for key in ["out_of_tree", "prepare_network"] {
        if let Some(v) = build.get(key) {
            if v.as_bool().is_none() {
                return Err(error(format!("build.{key}: expected boolean")));
            }
        }
    }
    for key in PHASES.into_iter().chain(["options", "flags_disable"]) {
        list(build, &[key])?;
    }
    if let Some(groups) = build.get("flags") {
        for value in table(groups, &[])?.values() {
            keys(value, &FLAG_KEYS, "build.flags")?;
            for k in FLAG_KEYS {
                list(value, &[k])?;
            }
        }
    }
    if let Some(variants) = data.get("variants") {
        for (name, v) in table(variants, &[])? {
            util::name(name)?;
            strings(
                v,
                &["description", "profile", "package_suffix", "localversion"],
                "variant",
            )?;
            keys(
                v,
                &[
                    "description",
                    "profile",
                    "local_build",
                    "package_suffix",
                    "localversion",
                    "kconfig",
                    "kconfig_keep",
                    "options",
                    "prepare",
                    "configure",
                    "build",
                    "check",
                    "install",
                ],
                "variant",
            )?;
            for key in PHASES
                .into_iter()
                .chain(["options", "kconfig", "kconfig_keep"])
            {
                list(v, &[key])?;
            }
            if let Some(suffix) = optional(v, &["package_suffix"]) {
                util::name(&format!("pkg{suffix}"))?;
            }
            if let Some(local) = v.get("local_build") {
                if local.as_bool().is_none() {
                    return Err(error("variant.local_build: expected boolean"));
                }
            }
        }
    }
    if let Some(subs) = data.get("subpackages") {
        for (name, v) in table(subs, &[])? {
            util::name(name)?;
            strings(v, &["description", "variant"], "subpackage")?;
            keys(v, &["description", "files", "variant"], "subpackage")?;
            let paths = list(v, &["files"])?;
            if paths.is_empty() {
                return Err(error("subpackage files cannot be empty"));
            }
            for path in paths {
                util::relative(&path)?;
            }
            if let Some(name) = optional(v, &["variant"]) {
                if get(&data, &["variants", name]).is_none() {
                    return Err(error(format!("unknown subpackage variant: {name}")));
                }
            }
        }
    }
    let recipe = Recipe { data, path };
    recipe.variant(None)?;
    Ok(recipe)
}
pub fn hex(value: &str, len: usize) -> Result<()> {
    if value.len() != len || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(error(format!(
            "expected strict {len}-character hexadecimal hash"
        )));
    }
    Ok(())
}
pub fn https(url: &str) -> Result<()> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| error("source URL must use HTTPS"))?;
    if rest.is_empty()
        || rest.starts_with('/')
        || rest.bytes().any(|b| b.is_ascii_whitespace())
        || rest.contains('@')
    {
        return Err(error("invalid HTTPS source URL"));
    }
    Ok(())
}
/// Recursive table merge; arrays and scalars replace rather than append.
pub fn merge(base: &mut Value, overlay: Value) {
    if let (Some(a), Some(b)) = (base.as_table_mut(), overlay.as_table()) {
        for (k, v) in b {
            if let Some(old) = a.get_mut(k) {
                merge(old, v.clone());
            } else {
                a.insert(k.clone(), v.clone());
            }
        }
    } else {
        *base = overlay;
    }
}
pub fn profiles(dir: &Path) -> Result<BTreeMap<String, Profile>> {
    let mut raw = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_some_and(|x| x == "toml") {
            let v = read(&p)?;
            keys(
                &v,
                &[
                    "profile",
                    "toolchains",
                    "flags",
                    "kernel",
                    "paths",
                    "build_systems",
                ],
                "profile root",
            )?;
            let n = string(&v, &["profile", "name"])?.to_owned();
            util::name(&n)?;
            if p.file_stem().and_then(|s| s.to_str()) != Some(&n) {
                return Err(error("profile name must match filename"));
            }
            raw.insert(n, v);
        }
    }
    fn resolve(
        n: &str,
        raw: &BTreeMap<String, Value>,
        out: &mut BTreeMap<String, Profile>,
        stack: &mut BTreeSet<String>,
    ) -> Result<Value> {
        if let Some(p) = out.get(n) {
            return Ok(p.data.clone());
        }
        if !stack.insert(n.into()) {
            return Err(error(format!(
                "profile inheritance cycle: {stack:?} -> {n}"
            )));
        }
        let v = raw
            .get(n)
            .ok_or_else(|| error(format!("unknown profile: {n}")))?;
        let mut resolved = if let Some(parent) = optional(v, &["profile", "inherits"]) {
            resolve(parent, raw, out, stack)?
        } else {
            Value::Table(Default::default())
        };
        merge(&mut resolved, v.clone());
        stack.remove(n);
        let header = get(&resolved, &["profile"]).ok_or_else(|| error("missing profile header"))?;
        keys(
            header,
            &[
                "name",
                "inherits",
                "description",
                "scope",
                "target",
                "march",
                "mtune",
                "default_toolchain",
                "flag_order",
            ],
            "profile",
        )?;
        if !["server", "local"].contains(&string(&resolved, &["profile", "scope"])?) {
            return Err(error("invalid profile scope"));
        }
        strings(
            header,
            &[
                "inherits",
                "description",
                "target",
                "march",
                "mtune",
                "default_toolchain",
            ],
            "profile",
        )?;
        let order = list(&resolved, &["profile", "flag_order"])?;
        if order.iter().collect::<BTreeSet<_>>().len() != order.len() {
            return Err(error("profile.flag_order contains duplicates"));
        }
        for (name, tools) in table(&resolved, &["toolchains"])? {
            util::name(name)?;
            keys(
                tools,
                &[
                    "description",
                    "cc",
                    "cxx",
                    "ld",
                    "ar",
                    "nm",
                    "ranlib",
                    "strip",
                    "objcopy",
                    "objdump",
                    "readelf",
                    "thinlto",
                    "ldflags",
                    "rustflags",
                ],
                "toolchain",
            )?;
            strings(
                tools,
                &[
                    "description",
                    "cc",
                    "cxx",
                    "ld",
                    "ar",
                    "nm",
                    "ranlib",
                    "strip",
                    "objcopy",
                    "objdump",
                    "readelf",
                ],
                "toolchain",
            )?;
            boolean(tools, "thinlto")?;
            list(tools, &["ldflags"])?;
            list(tools, &["rustflags"])?;
            for tool in ["cc", "cxx", "ld", "ar", "nm", "ranlib"] {
                string(tools, &[tool])?;
            }
        }
        let default_toolchain = string(&resolved, &["profile", "default_toolchain"])?;
        if get(&resolved, &["toolchains", default_toolchain]).is_none() {
            return Err(error("unknown default toolchain"));
        }
        if let Some(kernel) = resolved.get("kernel") {
            keys(kernel, &["make_flags", "kcflags", "kconfig"], "kernel")?;
            for key in ["make_flags", "kcflags", "kconfig"] {
                list(kernel, &[key])?;
            }
        }
        if let Some(systems) = resolved.get("build_systems") {
            keys(
                systems,
                &["cmake", "meson", "make", "autotools", "cargo", "custom"],
                "build_systems",
            )?;
            for value in table(systems, &[])?.values() {
                keys(value, &["options"], "build_systems options")?;
                list(value, &["options"])?;
            }
        }
        if let Some(paths) = resolved.get("paths") {
            for value in table(paths, &[])?.values() {
                if !value.as_str().is_some_and(|s| s.starts_with('/')) {
                    return Err(error("profile filesystem paths must be absolute strings"));
                }
            }
        }
        for group in order {
            let flags = get(&resolved, &["flags", &group])
                .ok_or_else(|| error(format!("missing flags.{group}")))?;
            keys(flags, &FLAG_KEYS, "flags")?;
            for key in FLAG_KEYS {
                list(flags, &[key])?;
            }
        }
        out.insert(
            n.into(),
            Profile {
                data: resolved.clone(),
            },
        );
        Ok(resolved)
    }
    let mut out = BTreeMap::new();
    for n in raw.keys() {
        resolve(n, &raw, &mut out, &mut BTreeSet::new())?;
    }
    Ok(out)
}
pub fn recipes(root: &Path) -> Result<Vec<Recipe>> {
    let mut paths = Vec::new();
    for group in ["base", "core", "desktop"] {
        let dir = root.join(group);
        if !dir.exists() {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path().join("recipe.toml");
            if path.is_file() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|p| parse(&fs::read_to_string(&p)?, p))
        .collect()
}
pub fn validate_profiles(recipes: &[Recipe], profiles: &BTreeMap<String, Profile>) -> Result<()> {
    for r in recipes {
        let mut variants = vec![None];
        if let Some(v) = get(&r.data, &["variants"]).and_then(Value::as_table) {
            variants.extend(v.values().map(Some));
        }
        for v in variants {
            let name = v
                .and_then(|v| optional(v, &["profile"]))
                .unwrap_or(string(&r.data, &["build", "profile"])?);
            let p = profiles
                .get(name)
                .ok_or_else(|| error(format!("{}: unknown profile {name}", r.name())))?;
            if optional(&p.data, &["profile", "scope"]) == Some("local")
                && v.and_then(|v| v.get("local_build"))
                    .and_then(Value::as_bool)
                    != Some(true)
            {
                return Err(error("local profile requires local_build=true"));
            }
            for group in list(&r.data, &["build", "flags_disable"])? {
                if get(&p.data, &["flags", &group]).is_none() {
                    return Err(error(format!("unknown disabled flag group: {group}")));
                }
            }
            if let Some(groups) = get(&r.data, &["build", "flags"]).and_then(Value::as_table) {
                for group in groups.keys() {
                    if get(&p.data, &["flags", group]).is_none() {
                        return Err(error(format!("unknown overridden flag group: {group}")));
                    }
                }
            }
            p.environment(r, v)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const MIN: &str = "[package]\nname='hello'\nversion='1.0'\nrelease=0\ndescription='hello'\nlicense='MIT'\n[source]\nurl='https://github.com/a/b.tar'\nsha256='aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'\n[build]\nsystem='custom'\nprofile='server-v3'\n";
    #[test]
    fn strict_parser() {
        assert!(parse(MIN, "recipe.toml".into()).is_ok());
        assert!(parse(&MIN.replace("system=", "sytem="), "recipe.toml".into()).is_err());
        assert!(parse(&MIN.replace("https:", "http:"), "recipe.toml".into()).is_err());
        assert!(hex("main", 40).is_err());
    }
    #[test]
    fn arrays_replace_tables_merge() {
        let mut a: Value = "[a]\nx=[1,2]\ny=3".parse().unwrap();
        merge(&mut a, "[a]\nx=[4]".parse().unwrap());
        assert_eq!(a["a"]["x"].as_array().unwrap().len(), 1);
        assert_eq!(a["a"]["y"].as_integer(), Some(3));
    }
    #[test]
    fn variants_append() {
        let r = parse(&format!("{MIN}build=['base']\n[variants.native]\nbuild=['native']\npackage_suffix='-native'"), "r".into()).unwrap();
        let v = r.variant(Some("native")).unwrap().unwrap();
        assert_eq!(r.steps("build", Some(v.1)).unwrap(), ["base", "native"]);
        assert_eq!(r.package_name(Some(v.1)), "hello-native");
    }

    #[test]
    fn missing_tables_and_wrong_optional_types_are_errors_not_panics() {
        for text in [
            "",
            "[package]\nname='a'",
            &MIN.replace("profile='server-v3'", "profile='server-v3'\ntoolchain=3"),
            &format!("{MIN}\n[variants.test]\nprofile=42"),
            &format!("{MIN}\n[subpackages.headers]\nfiles=['../outside']"),
        ] {
            assert!(parse(text, "recipe.toml".into()).is_err());
        }
    }
    #[test]
    fn inheritance_cycle_and_unknown_parent_are_rejected() {
        let dir = std::env::temp_dir().join(format!("builder-profiles-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.toml"), "[profile]\nname='a'\ninherits='b'").unwrap();
        fs::write(dir.join("b.toml"), "[profile]\nname='b'\ninherits='a'").unwrap();
        assert!(profiles(&dir)
            .unwrap_err()
            .to_string()
            .contains("inheritance cycle"));
        fs::remove_file(dir.join("b.toml")).unwrap();
        assert!(profiles(&dir)
            .unwrap_err()
            .to_string()
            .contains("unknown profile"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn flag_group_replacement_is_not_an_append() {
        let profiles = profiles(Path::new("tests/fixtures/recipes/profiles")).unwrap();
        let r = parse(
            &format!("{MIN}\n[build.flags.optimize]\ncflags=['-O2']"),
            "recipe.toml".into(),
        )
        .unwrap();
        let env = profiles["server-v3"].environment(&r, None).unwrap();
        assert!(env["CFLAGS"].contains("-O2"));
        assert!(!env["CFLAGS"].contains("-O3"));
        assert!(env["CXXFLAGS"].contains("-O2"));
        assert!(!env["LDFLAGS"].contains("-Wl,-O2"));
        assert!(env["CFLAGS"].contains("-flto=thin"));
    }
}
