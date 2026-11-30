pub mod hardware_scan;
pub mod limine_updater;
use crate::{error, sandbox::Sandbox, util, Result};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub fn verify_image(path: &Path) -> Result<()> {
    let mut file = fs::File::open(path)?;
    if file.metadata()?.len() < 4096 {
        return Err(error("kernel image is truncated"));
    }
    let mut magic = [0_u8; 4];
    file.seek(SeekFrom::Start(0x202))?;
    file.read_exact(&mut magic)?;
    if &magic != b"HdrS" {
        return Err(error("kernel image lacks x86 Linux boot protocol header"));
    }
    file.seek(SeekFrom::Start(0x1fe))?;
    file.read_exact(&mut magic[..2])?;
    if magic[..2] != [0x55, 0xaa] {
        return Err(error("kernel image lacks boot signature"));
    }
    Ok(())
}
pub fn build_native(sandbox: &Sandbox, base_config: &Path, system_root: &Path) -> Result<()> {
    let boot = system_root.join("boot");
    let limine = boot.join("limine/limine.conf");
    let _lock = util::Lock::acquire(&boot.join("limine/.builder.lock"))?;
    let original = fs::read_to_string(&limine)?;
    let fallback = limine_updater::fallback_path(&original)?;
    verify_image(&boot.join(&fallback))?;
    let rendered = limine_updater::render(&original)?;
    let fallback_block = rendered
        .split_once(limine_updater::FALLBACK)
        .ok_or_else(|| error("missing fallback"))?
        .1;
    if fallback_block
        .lines()
        .take_while(|l| !l.starts_with('/'))
        .any(|l| l.trim_start().starts_with("module_path:"))
    {
        return Err(error("native deployment currently requires an initramfs-free base kernel; refusing to reuse a base initramfs with new modules"));
    }
    fs::copy(base_config, sandbox.work.join("source/.config"))?;
    let snapshot = format!(
        "Module                  Size  Used by\n{}",
        fs::read_to_string("/proc/modules")?
    );
    fs::write(sandbox.work.join("lsmod"), snapshot)?;
    let fragment = sandbox
        .environment
        .get("KCONFIG_FRAGMENT")
        .map(String::as_str)
        .unwrap_or("");
    let mut commands = hardware_scan::fragment_commands(fragment)?;
    commands.push_str("scripts/config --file .config --disable LOCALVERSION_AUTO --set-str LOCALVERSION '-ru-linux-native'\nmake LLVM=1 LLVM_IAS=1 olddefconfig\ncp .config /build/pre-localmodconfig.config\nyes '' | make LLVM=1 LLVM_IAS=1 LSMOD=/build/lsmod localmodconfig\n");
    sandbox.run("/build/source", &commands, false)?;
    // Snapshot includes fragment overrides, before localmodconfig can demote a built-in root FS.
    let base = fs::read_to_string(sandbox.work.join("pre-localmodconfig.config"))?;
    let builtin: Vec<_> = hardware_scan::states(&base)
        .into_iter()
        .filter(|(_, v)| v == "y")
        .map(|(k, _)| k)
        .collect();
    let config_path = sandbox.work.join("source/.config");
    let extra: Vec<String> = sandbox
        .environment
        .get("KCONFIG_KEEP")
        .map(|s| s.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default();
    let current = fs::read_to_string(&config_path)?;
    let mut protected = hardware_scan::protect(&current, &extra)?;
    for sym in hardware_scan::protected(&extra)? {
        if builtin.contains(&sym) {
            protected =
                protected.replace(&format!("CONFIG_{sym}=m\n"), &format!("CONFIG_{sym}=y\n"));
        }
    }
    util::atomic_write(&config_path, protected.as_bytes())?;
    sandbox.run(
        "/build/source",
        "make LLVM=1 LLVM_IAS=1 olddefconfig",
        false,
    )?;
    hardware_scan::verify(&fs::read_to_string(&config_path)?, &extra, &builtin)?;
    sandbox.run("/build/source", "make LLVM=1 LLVM_IAS=1 -j\"$JOBS\" KCFLAGS=\"-march=native -mtune=native -O3\" all\nmake LLVM=1 LLVM_IAS=1 INSTALL_MOD_PATH=/build/dest/usr modules_install\nmake -s LLVM=1 LLVM_IAS=1 kernelrelease > /build/kernelrelease", false)?;
    let version = fs::read_to_string(sandbox.work.join("kernelrelease"))?;
    let version = version.trim();
    util::name(version)?;
    if !version.ends_with("-ru-linux-native") {
        return Err(error("unexpected native kernel release"));
    }
    let image = sandbox.work.join("source/arch/x86/boot/bzImage");
    verify_image(&image)?;
    let modules = sandbox.work.join("dest/usr/lib/modules").join(version);
    let target = system_root.join("usr/lib/modules").join(version);
    if target.exists() {
        return Err(error(
            "native module version already exists; increment localversion before replacement",
        ));
    }
    fs::create_dir_all(
        target
            .parent()
            .ok_or_else(|| error("invalid module target"))?,
    )?;
    let temp_modules = target.with_extension("tmp");
    copy_tree(&modules, &temp_modules)?;
    fs::rename(&temp_modules, &target)?;
    let image_target = boot.join("vmlinuz-ru-linux-native");
    // Stream image to ESP staging file, then atomic rename; never touch the fallback image.
    let temp_image = image_target.with_extension("tmp");
    fs::copy(&image, &temp_image)?;
    fs::File::open(&temp_image)?.sync_all()?;
    verify_image(&temp_image)?;
    fs::rename(temp_image, &image_target)?;
    fs::File::open(&boot)?.sync_all()?;
    if fs::read_to_string(&limine)? != original {
        return Err(error(
            "Limine config changed during kernel build; refusing overwrite",
        ));
    }
    limine_updater::update(&limine)?;
    Ok(())
}
pub fn copy_tree(source: &Path, target: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let out = target.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_tree(&entry.path(), &out)?;
        } else if ty.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(entry.path())?, out)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &out)?;
            fs::File::open(out)?.sync_all()?;
        } else {
            return Err(error(
                "special files are not permitted in staged module trees",
            ));
        }
    }
    fs::File::open(target)?.sync_all()?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_non_kernel_image() {
        assert!(verify_image(Path::new("Cargo.toml")).is_err());
    }

    #[test]
    fn accepts_x86_boot_header_but_rejects_corruption() {
        let path = std::env::temp_dir().join(format!("builder-bzimage-{}", std::process::id()));
        let mut bytes = vec![0_u8; 4096];
        bytes[0x202..0x206].copy_from_slice(b"HdrS");
        bytes[0x1fe..0x200].copy_from_slice(&[0x55, 0xaa]);
        fs::write(&path, &bytes).unwrap();
        verify_image(&path).unwrap();
        bytes[0x202] = 0;
        fs::write(&path, &bytes).unwrap();
        assert!(verify_image(&path).is_err());
        fs::remove_file(path).unwrap();
    }
}
