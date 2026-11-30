use ru_linux_builder::{cli, config::Config, engine, Result};
use std::path::Path;
fn run() -> Result<()> {
    let args = cli::command().get_matches();
    let config = Config::load(&args)?;
    match args.subcommand() {
        Some(("validate", _)) => engine::validate(&config),
        Some(("build", m)) => engine::build(
            &config,
            m.get_one::<String>("package").expect("required package"),
            m.get_one::<String>("variant").map(String::as_str),
            m.get_flag("force"),
        ),
        Some(("clean", _)) => engine::clean(&config),
        Some(("build-native-kernel", m)) => engine::native(
            &config,
            Path::new(m.get_one::<String>("base-config").expect("required config")),
            Path::new(
                m.get_one::<String>("system-root")
                    .expect("default system root"),
            ),
        ),
        _ => Err(ru_linux_builder::error("missing command")),
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
