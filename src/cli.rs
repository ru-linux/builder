use clap::{Arg, ArgAction, Command};

/// Kept separate from dispatch so argument validation never performs I/O.
pub fn command() -> Command {
    let path = |name: &'static str| Arg::new(name).long(name).global(true).value_name("PATH");
    Command::new("ru-linux-builder")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Commit-pinned, isolated ru-linux package and native kernel builder")
        .arg(path("config").default_value("builder.toml"))
        .arg(path("recipes"))
        .arg(path("cache"))
        .arg(path("work"))
        .arg(path("output"))
        .arg(path("rootfs"))
        .arg(path("apk"))
        .arg(
            Arg::new("jobs")
                .long("jobs")
                .global(true)
                .value_parser(clap::value_parser!(usize)),
        )
        .subcommand_required(true)
        .subcommand(
            Command::new("validate").about("Validate recipes, profiles, and dependency DAG"),
        )
        .subcommand(
            Command::new("build")
                .arg(Arg::new("package").required(true))
                .arg(Arg::new("variant").long("variant"))
                .arg(Arg::new("force").long("force").action(ArgAction::SetTrue)),
        )
        .subcommand(Command::new("clean").about("Remove only marked builder workspaces"))
        .subcommand(
            Command::new("build-native-kernel")
                .arg(Arg::new("base-config").long("base-config").required(true))
                .arg(
                    Arg::new("system-root")
                        .long("system-root")
                        .default_value("/"),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_commands() {
        assert!(command()
            .try_get_matches_from(["builder", "build", "linux", "--variant", "generic"])
            .is_ok());
        assert!(command()
            .try_get_matches_from(["builder", "build"])
            .is_err());
        assert!(command()
            .try_get_matches_from(["builder", "unknown"])
            .is_err());
    }
}
