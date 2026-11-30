pub mod graph;
pub mod parser;
use crate::{error, Result};
use std::{collections::BTreeMap, path::PathBuf};
use toml::Value;

pub const PHASES: [&str; 5] = ["prepare", "configure", "build", "check", "install"];
pub const FLAG_KEYS: [&str; 5] = ["cppflags", "cflags", "cxxflags", "ldflags", "rustflags"];
pub fn get<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut v = v;
    for key in path {
        v = v.get(*key)?;
    }
    Some(v)
}
pub fn string<'a>(v: &'a Value, path: &[&str]) -> Result<&'a str> {
    get(v, path)
        .and_then(Value::as_str)
        .ok_or_else(|| error(format!("{}: expected string", path.join("."))))
}
pub fn optional<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    get(v, path).and_then(Value::as_str)
}
pub fn list(v: &Value, path: &[&str]) -> Result<Vec<String>> {
    match get(v, path) {
        None => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|s| {
                s.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| error(format!("{}: expected string array", path.join("."))))
            })
            .collect(),
        _ => Err(error(format!("{}: expected array", path.join(".")))),
    }
}
pub fn table<'a>(v: &'a Value, path: &[&str]) -> Result<&'a toml::value::Table> {
    get(v, path)
        .and_then(Value::as_table)
        .ok_or_else(|| error(format!("{}: expected table", path.join("."))))
}
#[derive(Clone, Debug)]
pub struct Recipe {
    pub data: Value,
    pub path: PathBuf,
}
impl Recipe {
    pub fn name(&self) -> &str {
        self.data["package"]["name"]
            .as_str()
            .expect("validated recipe")
    }
    pub fn variant(&self, requested: Option<&str>) -> Result<Option<(String, &Value)>> {
        let name = requested.or_else(|| optional(&self.data, &["build", "default_variant"]));
        name.map(|n| {
            get(&self.data, &["variants", n])
                .map(|v| (n.to_owned(), v))
                .ok_or_else(|| error(format!("unknown variant: {n}")))
        })
        .transpose()
    }
    pub fn package_name(&self, variant: Option<&Value>) -> String {
        format!(
            "{}{}",
            self.name(),
            variant
                .and_then(|v| optional(v, &["package_suffix"]))
                .unwrap_or("")
        )
    }
    pub fn steps(&self, phase: &str, variant: Option<&Value>) -> Result<Vec<String>> {
        let mut out = list(&self.data, &["build", phase])?;
        if let Some(v) = variant {
            out.extend(list(v, &[phase])?);
        }
        Ok(out)
    }
}
#[derive(Clone, Debug)]
pub struct Profile {
    pub data: Value,
}
impl Profile {
    pub fn environment(
        &self,
        recipe: &Recipe,
        variant: Option<&Value>,
    ) -> Result<BTreeMap<String, String>> {
        let tool = optional(&recipe.data, &["build", "toolchain"])
            .unwrap_or(string(&self.data, &["profile", "default_toolchain"])?);
        let tools = table(&self.data, &["toolchains", tool])?;
        let mut env = BTreeMap::new();
        for (k, v) in tools {
            if let Some(v) = v.as_str() {
                if k != "description" {
                    env.insert(k.to_uppercase(), v.to_owned());
                }
            }
        }
        let disabled = list(&recipe.data, &["build", "flags_disable"])?;
        let order = list(&self.data, &["profile", "flag_order"])?;
        for key in FLAG_KEYS {
            let mut flags = if matches!(key, "ldflags" | "rustflags") {
                list(&self.data, &["toolchains", tool, key])?
            } else {
                Vec::new()
            };
            for group in &order {
                if disabled.contains(group) {
                    continue;
                }
                let value = get(&recipe.data, &["build", "flags", group])
                    .or_else(|| get(&self.data, &["flags", group]))
                    .ok_or_else(|| error(format!("unknown flag group: {group}")))?;
                let selected = if key == "cxxflags" && value.get(key).is_none() {
                    "cflags"
                } else {
                    key
                };
                flags.extend(list(value, &[selected])?);
            }
            if tools.get("thinlto").and_then(Value::as_bool) == Some(false)
                && flags.iter().any(|s| s.contains("flto=thin"))
            {
                return Err(error("GNU toolchain requires flags_disable = ['lto']"));
            }
            env.insert(key.to_uppercase(), flags.join(" "));
        }
        env.insert(
            "KMAKEFLAGS".into(),
            list(&self.data, &["kernel", "make_flags"])?.join(" "),
        );
        env.insert(
            "KCFLAGS".into(),
            list(&self.data, &["kernel", "kcflags"])?.join(" "),
        );
        let mut fragment = list(&self.data, &["kernel", "kconfig"])?;
        if let Some(v) = variant {
            fragment.extend(list(v, &["kconfig"])?);
        }
        env.insert("KCONFIG_FRAGMENT".into(), fragment.join(" "));
        env.insert(
            "KCONFIG_KEEP".into(),
            variant
                .map(|v| list(v, &["kconfig_keep"]))
                .transpose()?
                .unwrap_or_default()
                .join(" "),
        );
        env.insert(
            "KERNEL_LOCALVERSION".into(),
            variant
                .and_then(|v| optional(v, &["localversion"]))
                .unwrap_or("")
                .into(),
        );
        if let Ok(paths) = table(&self.data, &["paths"]) {
            for (key, value) in paths {
                if let Some(s) = value.as_str() {
                    env.insert(key.to_uppercase(), s.into());
                }
            }
        }
        Ok(env)
    }
}
