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

    #[test]
    fn injects_profile_and_kernel_contract_without_host_environment() {
        let profiles = crate::recipe::parser::profiles(std::path::Path::new(
            "tests/fixtures/recipes/profiles",
        ))
        .unwrap();
        let recipe = crate::recipe::parser::parse(
            include_str!("../../tests/fixtures/recipes/base/hello/recipe.toml"),
            "recipe.toml".into(),
        )
        .unwrap();
        let env = super::environment(&profiles["server-v3"], &recipe, None, 3).unwrap();
        for key in [
            "BUILDDIR",
            "DESTDIR",
            "JOBS",
            "FILES",
            "PATCHES",
            "KCFLAGS",
            "KCONFIG_FRAGMENT",
            "KCONFIG_KEEP",
        ] {
            assert!(env.contains_key(key));
        }
        assert_eq!(env["JOBS"], "3");
        assert_eq!(env["BUILDDIR"], "/build/out");
        assert_ne!(env["BUILDDIR"], env["DESTDIR"]);
        assert!(env["KCFLAGS"].contains("-march=x86-64-v3"));
        assert!(!env.contains_key("LD_PRELOAD"));
        assert!(super::environment(&profiles["server-v3"], &recipe, None, 0).is_err());
    }
}
