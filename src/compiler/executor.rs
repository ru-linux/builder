use crate::{sandbox::Sandbox, util, Result};
use std::process::Command;

pub fn execute(sandbox: &Sandbox, cwd: &str, commands: &[String], network: bool) -> Result<()> {
    if commands.is_empty() {
        return Ok(());
    }
    let script = commands.join("\n");
    util::run(Command::new("/bin/sh").args(["-n", "-c", &script]))?;
    sandbox.run(cwd, &script, network)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn posix_syntax_errors_are_rejected() {
        assert!(util::run(Command::new("/bin/sh").args(["-n", "-c", "for broken"])).is_err());
    }
}
