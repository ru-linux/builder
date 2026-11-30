pub mod executor;
use crate::{
    error,
    recipe::{get, list, optional, string, Profile, Recipe, PHASES},
    sandbox::Sandbox,
    util::quote,
    Result,
};
use toml::Value;

pub fn defaults(
    system: &str,
    phase: &str,
    options: &[String],
    profile: &Profile,
) -> Result<Vec<String>> {
    let opts = options
        .iter()
        .map(|s| quote(s))
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = optional(&profile.data, &["paths", "prefix"]).unwrap_or("/usr");
    let text = match (system, phase) {
        ("cmake", "configure") => format!("cmake -S /build/source -B \"$BUILDDIR\" {opts}"),
        ("cmake", "build") => "cmake --build \"$BUILDDIR\" --parallel \"$JOBS\"".into(),
        ("cmake", "install") => "cmake --install \"$BUILDDIR\"".into(),
        ("meson", "configure") => format!("meson setup \"$BUILDDIR\" /build/source --prefix={} {opts}", quote(prefix)),
        ("meson", "build") => "ninja -C \"$BUILDDIR\" -j \"$JOBS\"".into(),
        ("meson", "install") => "meson install -C \"$BUILDDIR\" --no-rebuild --destdir \"$DESTDIR\"".into(),
        ("autotools", "configure") => format!("/build/source/configure --prefix={} {opts}", quote(prefix)),
        ("autotools" | "make", "build") => format!("make -j\"$JOBS\" {opts}"),
        ("autotools" | "make", "install") => format!("make DESTDIR=\"$DESTDIR\" {opts} install"),
        ("cargo", "build") => format!("cargo build --frozen --offline --release -j \"$JOBS\" {opts}"),
        ("cargo", "install") => format!("cargo install --frozen --offline --path /build/source --root \"$DESTDIR{prefix}\" --target-dir \"$BUILDDIR\" {opts}; rm -f \"$DESTDIR{prefix}/.crates.toml\" \"$DESTDIR{prefix}/.crates2.json\""),
        ("custom", _) | (_, "prepare" | "check") | ("make" | "cargo", "configure") => String::new(),
        _ => return Err(error(format!("unsupported driver/phase: {system}/{phase}"))),
    };
    Ok(if text.is_empty() { vec![] } else { vec![text] })
}
pub fn compile(
    sandbox: &Sandbox,
    recipe: &Recipe,
    profile: &Profile,
    variant: Option<&Value>,
) -> Result<()> {
    let system = string(&recipe.data, &["build", "system"])?;
    let mut options = list(&profile.data, &["build_systems", system, "options"])?;
    options.extend(list(&recipe.data, &["build", "options"])?);
    if let Some(v) = variant {
        options.extend(list(v, &["options"])?);
    }
    executor::execute(sandbox, "/build/source", &["for patch in /patches/*.patch /files/*.patch; do [ -f \"$patch\" ] || continue; patch -p1 < \"$patch\"; done".into()], false)?;
    for phase in PHASES {
        let mut commands = list(&recipe.data, &["build", phase])?;
        if commands.is_empty() {
            commands = defaults(system, phase, &options, profile)?;
        }
        if let Some(v) = variant {
            commands.extend(list(v, &[phase])?);
        }
        let out =
            get(&recipe.data, &["build", "out_of_tree"]).and_then(Value::as_bool) == Some(true);
        let cwd = if out && matches!(system, "make" | "autotools") && phase != "prepare" {
            "/build/out"
        } else {
            "/build/source"
        };
        let network = phase == "prepare"
            && get(&recipe.data, &["build", "prepare_network"]).and_then(Value::as_bool)
                == Some(true);
        executor::execute(sandbox, cwd, &commands, network)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_drivers_generate_posix_and_quote_options() {
        let p = Profile {
            data: "[paths]\nprefix='/usr'".parse().unwrap(),
        };
        for system in ["cmake", "meson", "make", "cargo", "custom", "autotools"] {
            for phase in PHASES {
                let commands = defaults(system, phase, &["x; touch /host".into()], &p).unwrap();
                let text = commands.join("\n");
                crate::util::run(std::process::Command::new("/bin/sh").args(["-n", "-c", &text]))
                    .unwrap();
                if text.contains("touch") {
                    assert!(text.contains("'x; touch /host'"));
                }
            }
        }
    }
}
