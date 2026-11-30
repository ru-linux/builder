use crate::{error, util, Result};
use std::{fs, path::Path};
pub const NATIVE: &str = "/ru-linux (Native Kernel)";
pub const FALLBACK: &str = "/ru-linux (Fallback Base Kernel)";

pub fn render(old: &str) -> Result<String> {
    let mut preamble = Vec::new();
    let mut entries: Vec<Vec<&str>> = Vec::new();
    for line in old.lines() {
        if line.starts_with('/') && !line.starts_with("//") {
            entries.push(vec![line]);
        } else if let Some(entry) = entries.last_mut() {
            entry.push(line);
        } else {
            preamble.push(line);
        }
    }
    let fallback = entries
        .iter()
        .find(|e| e[0].trim() == FALLBACK)
        .or_else(|| {
            entries.iter().find(|e| {
                e[0].trim() != NATIVE
                    && e.iter().any(|s| s.trim() == "protocol: linux")
                    && e.iter()
                        .any(|s| s.trim().starts_with("path: boot():/vmlinuz-ru-linux"))
            })
        })
        .ok_or_else(|| {
            error("Limine has no usable base kernel entry; refusing to remove fallback")
        })?;
    if !fallback.iter().any(|s| s.trim() == "protocol: linux")
        || fallback.iter().any(|s| s.starts_with("//"))
    {
        return Err(error("fallback must be a standalone Linux entry"));
    }
    if entries.iter().filter(|e| e[0].trim() == FALLBACK).count() > 1 {
        return Err(error("duplicate fallback entries"));
    }
    if fallback
        .iter()
        .filter(|s| s.trim().starts_with("path:"))
        .count()
        != 1
    {
        return Err(error("fallback must have exactly one kernel path"));
    }
    let mut out = String::with_capacity(old.len() + 200);
    for line in preamble {
        if !line.trim_start().starts_with("default_entry:") {
            out.push_str(line);
            out.push('\n');
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("default_entry: 1\n\n");
    out.push_str(NATIVE);
    out.push('\n');
    for line in &fallback[1..] {
        if line.trim_start().starts_with("path:") {
            out.push_str("    path: boot():/vmlinuz-ru-linux-native\n");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(FALLBACK);
    out.push('\n');
    for line in &fallback[1..] {
        out.push_str(line);
        out.push('\n');
    }
    for entry in &entries {
        if entry[0].trim() == NATIVE || std::ptr::eq(entry, fallback) {
            continue;
        }
        for line in entry {
            out.push_str(line);
            out.push('\n');
        }
    }
    Ok(out)
}
pub fn fallback_path(config: &str) -> Result<String> {
    let updated = render(config)?;
    let after = updated
        .split_once(FALLBACK)
        .ok_or_else(|| error("missing fallback"))?
        .1;
    let path = after
        .lines()
        .take_while(|l| !l.starts_with('/'))
        .find_map(|l| l.trim().strip_prefix("path: boot():/"))
        .ok_or_else(|| error("fallback must use a boot():/ path"))?;
    util::relative(path)?;
    if path == "vmlinuz-ru-linux-native" {
        return Err(error("fallback points to native image"));
    }
    Ok(path.into())
}
pub fn update(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(error("refusing symlink Limine config"));
    }
    let old = fs::read_to_string(path)?;
    let new = render(&old)?;
    let backup = path.with_extension("conf.bak");
    if !backup.exists() {
        util::atomic_write(&backup, old.as_bytes())?;
    }
    util::atomic_write(path, new.as_bytes())
}
#[cfg(test)]
mod tests {
    use super::*;
    const BASE: &str = "timeout: 2\ndefault_entry: 2\n${ROOT}=root=PARTLABEL=ru-linux\n/ru-linux (Fallback Base Kernel)\n    protocol: linux\n    path: boot():/vmlinuz-ru-linux\n    cmdline: ${ROOT} rootwait\n    module_path: boot():/initramfs-base\n/Other\n    protocol: efi\n";
    #[test]
    fn preserves_fallback_cmdline_and_modules() {
        let out = render(BASE).unwrap();
        assert!(out.contains("default_entry: 1"));
        assert_eq!(out.matches(FALLBACK).count(), 1);
        assert_eq!(out.matches(NATIVE).count(), 1);
        assert_eq!(out.matches("cmdline: ${ROOT} rootwait").count(), 2);
        assert_eq!(
            out.matches("module_path: boot():/initramfs-base").count(),
            2
        );
        assert!(out.contains("/Other"));
        assert_eq!(out, render(&out).unwrap());
        assert_eq!(fallback_path(BASE).unwrap(), "vmlinuz-ru-linux");
    }
    #[test]
    fn refuses_missing_fallback() {
        assert!(render("/Native\npath: boot():/native").is_err());
    }
    #[test]
    fn durable_backup() {
        let dir = std::env::temp_dir().join(format!("limine-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("limine.conf");
        fs::write(&path, BASE).unwrap();
        update(&path).unwrap();
        update(&path).unwrap();
        assert_eq!(
            fs::read_to_string(path.with_extension("conf.bak")).unwrap(),
            BASE
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn duplicate_fallback_and_non_linux_protocol_are_rejected() {
        assert!(render(&format!("{BASE}{BASE}")).is_err());
        assert!(render(&BASE.replace("protocol: linux", "protocol: efi")).is_err());
        assert!(fallback_path(&BASE.replace("/vmlinuz-ru-linux", "/../outside")).is_err());
        assert!(
            fallback_path(&BASE.replace("/vmlinuz-ru-linux", "/vmlinuz-ru-linux-native")).is_err()
        );
    }
}
