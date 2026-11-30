pub mod env;
use crate::{error, util, Result};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// A pre-provisioned toolchain rootfs is mandatory. No host-library bind mounts or unsafe fallback.
pub struct Sandbox {
    pub rootfs: PathBuf,
    pub work: PathBuf,
    pub files: PathBuf,
    pub patches: PathBuf,
    pub environment: BTreeMap<String, String>,
}
const LAUNCHER: &str = r#"
set -eu
root=$1; work=$2; files=$3; patches=$4; cwd=$5; script=$6
mount --make-rprivate /
mount --bind "$root" "$root"
mount -o remount,bind,ro "$root"
mount --bind "$work" "$root/build"
mount --bind "$files" "$root/files"
mount -o remount,bind,ro "$root/files"
mount --bind "$patches" "$root/patches"
mount -o remount,bind,ro "$root/patches"
mount -t tmpfs -o mode=1777,nosuid,nodev tmpfs "$root/tmp"
mount -t proc -o nosuid,nodev,noexec proc "$root/proc"
for dev in null zero random urandom; do mount --bind "/dev/$dev" "$root/dev/$dev"; done
exec chroot "$root" /bin/sh -eu -c 'cd "$1"; exec /bin/sh -eu -c "$2"' builder "$cwd" "$script"
"#;
impl Sandbox {
    pub fn validate(&self) -> Result<()> {
        for dir in [&self.rootfs, &self.work, &self.files, &self.patches] {
            if !dir.is_absolute() || !dir.is_dir() {
                return Err(error(format!(
                    "sandbox needs an absolute directory: {}",
                    dir.display()
                )));
            }
        }
        for relative in [
            "bin/sh",
            "build",
            "files",
            "patches",
            "tmp",
            "proc",
            "dev/null",
            "dev/zero",
            "dev/random",
            "dev/urandom",
        ] {
            if !self.rootfs.join(relative).exists() {
                return Err(error(format!(
                    "rootfs missing {relative}; provision the toolchain first"
                )));
            }
        }
        let root = fs::canonicalize(&self.rootfs)?;
        if root == Path::new("/") {
            return Err(error("host / cannot be a build rootfs"));
        }
        for dir in [&self.work, &self.files, &self.patches] {
            let p = fs::canonicalize(dir)?;
            if p.starts_with(&root) || root.starts_with(&p) {
                return Err(error("rootfs and build bind mounts must not overlap"));
            }
        }
        for p in ["build", "files", "patches", "tmp", "proc", "dev"] {
            if fs::symlink_metadata(self.rootfs.join(p))?
                .file_type()
                .is_symlink()
            {
                return Err(error(format!("rootfs mountpoint must not be symlink: {p}")));
            }
        }
        Ok(())
    }
    pub fn run(&self, cwd: &str, script: &str, network: bool) -> Result<()> {
        self.validate()?;
        if !cwd.starts_with("/build/") || cwd.contains("..") {
            return Err(error("sandbox cwd must be under /build"));
        }
        let mut command = Command::new("unshare");
        command.args([
            "--user",
            "--map-root-user",
            "--mount",
            "--pid",
            "--fork",
            "--uts",
            "--ipc",
        ]);
        if !network {
            command.arg("--net");
        }
        command
            .args(["/bin/sh", "-eu", "-c", LAUNCHER, "builder"])
            .arg(&self.rootfs)
            .arg(&self.work)
            .arg(&self.files)
            .arg(&self.patches)
            .arg(cwd)
            .arg(script)
            .env_clear()
            .envs(&self.environment);
        util::run(&mut command).map_err(|e| {
            error(format!(
                "isolated build failed (namespaces/chroot are mandatory): {e}"
            ))
        })
    }
    /// Untrusted tar contents are unpacked only inside an already isolated, read-only rootfs.
    pub fn unpack(&self) -> Result<()> {
        self.run(
            "/build/source",
            "tar --no-same-owner -xf .source-archive --strip-components 1; rm .source-archive",
            false,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_host_fallback() {
        let s = Sandbox {
            rootfs: "/".into(),
            work: "/tmp".into(),
            files: "/tmp".into(),
            patches: "/tmp".into(),
            environment: BTreeMap::new(),
        };
        assert!(s.validate().is_err());
    }
    #[test]
    fn launcher_is_posix() {
        util::run(Command::new("/bin/sh").args(["-n", "-c", LAUNCHER])).unwrap();
        assert!(LAUNCHER.contains("remount,bind,ro"));
    }
}
