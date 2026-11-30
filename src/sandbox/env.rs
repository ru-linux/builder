use crate::{
    error,
    recipe::{Profile, Recipe},
    Result,
};
use std::collections::BTreeMap;

pub fn environment(
    profile: &Profile,
    recipe: &Recipe,
    variant: Option<&toml::Value>,
    jobs: usize,
) -> Result<BTreeMap<String, String>> {
    if jobs == 0 {
        return Err(error("jobs must be greater than zero"));
    }
    let mut env = profile.environment(recipe, variant)?;
    for (key, value) in [
        ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
        ("HOME", "/tmp"),
        ("TMPDIR", "/tmp"),
        ("LC_ALL", "C"),
        ("TZ", "UTC"),
        ("SOURCE_DATE_EPOCH", "0"),
        ("BUILDDIR", "/build/out"),
        ("DESTDIR", "/build/dest"),
        ("FILES", "/files"),
        ("PATCHES", "/patches"),
        ("CARGO_TARGET_DIR", "/build/out"),
    ] {
        env.insert(key.into(), value.into());
    }
    env.insert("JOBS".into(), jobs.to_string());
    env.insert("CMAKE_BUILD_PARALLEL_LEVEL".into(), jobs.to_string());
    env.insert("CARGO_BUILD_JOBS".into(), jobs.to_string());
    Ok(env)
}
#[cfg(test)]
mod tests {
    #[test]
    fn contract_names_are_distinct() {
        let keys = [
            "BUILDDIR",
            "DESTDIR",
            "JOBS",
            "FILES",
            "PATCHES",
            "KCFLAGS",
            "KCONFIG_FRAGMENT",
            "KCONFIG_KEEP",
        ];
        let set: std::collections::BTreeSet<_> = keys.into_iter().collect();
        assert_eq!(set.len(), 8);
    }
}
