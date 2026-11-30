use crate::{error, util::quote, Result};
use std::collections::BTreeMap;

pub const KEEP: &[&str] = &[
    "USB_XHCI_HCD",
    "USB_XHCI_PCI",
    "BLK_DEV_SD",
    "USB_STORAGE",
    "USB_UAS",
    "USB_HID",
    "HID_GENERIC",
    "EXT4_FS",
    "BTRFS_FS",
    "XFS_FS",
    "EXFAT_FS",
    "NTFS3_FS",
    "VFAT_FS",
    "NLS_CODEPAGE_437",
    "NLS_ISO8859_1",
    "NLS_UTF8",
    "OVERLAY_FS",
    "ZRAM",
    "ZSTD_COMPRESS",
];
pub const BUILTIN: &[&str] = &[
    "MODULES",
    "BLOCK",
    "PCI",
    "USB_SUPPORT",
    "USB",
    "SCSI",
    "INPUT",
    "HID",
    "SWAP",
    "ZSMALLOC",
];
pub fn symbol(s: &str) -> Result<()> {
    if s.is_empty()
        || !s
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(error(format!("invalid Kconfig symbol: {s}")));
    }
    Ok(())
}
pub fn states(config: &str) -> BTreeMap<String, String> {
    config
        .lines()
        .filter_map(|line| {
            let (k, v) = line.strip_prefix("CONFIG_")?.split_once('=')?;
            Some((k.into(), v.into()))
        })
        .collect()
}
pub fn protected(extra: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = KEEP.iter().chain(BUILTIN).map(|s| (*s).into()).collect();
    for s in extra {
        symbol(s)?;
        out.push(s.clone());
    }
    out.sort();
    out.dedup();
    Ok(out)
}
/// Preserve built-ins: demoting the root filesystem to a module can make a no-initramfs machine unbootable.
pub fn protect(config: &str, extra: &[String]) -> Result<String> {
    let previous = states(config);
    let all = protected(extra)?;
    let mut out = String::with_capacity(config.len() + all.len() * 32);
    for line in config.lines() {
        let key = line
            .strip_prefix("CONFIG_")
            .and_then(|s| s.split_once('=').map(|(k, _)| k))
            .or_else(|| {
                line.strip_prefix("# CONFIG_")
                    .and_then(|s| s.strip_suffix(" is not set"))
            });
        if key.is_some_and(|k| all.iter().any(|s| s == k)) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    for s in all {
        let state = if BUILTIN.contains(&s.as_str()) || previous.get(&s).is_some_and(|v| v == "y") {
            "y"
        } else {
            "m"
        };
        out.push_str(&format!("CONFIG_{s}={state}\n"));
    }
    Ok(out)
}
pub fn verify(config: &str, extra: &[String], originally_builtin: &[String]) -> Result<()> {
    let values = states(config);
    for s in protected(extra)? {
        let value = values.get(&s).map(String::as_str);
        if !matches!(value, Some("y" | "m")) {
            return Err(error(format!(
                "olddefconfig removed protected CONFIG_{s}; check Kconfig dependencies"
            )));
        }
        if (BUILTIN.contains(&s.as_str()) || originally_builtin.contains(&s)) && value != Some("y")
        {
            return Err(error(format!("protected built-in CONFIG_{s} was demoted")));
        }
    }
    Ok(())
}
pub fn fragment_commands(fragment: &str) -> Result<String> {
    let mut out = String::new();
    for kv in fragment.split_whitespace() {
        let (s, v) = kv
            .split_once('=')
            .ok_or_else(|| error("KCONFIG_FRAGMENT must contain SYMBOL=value pairs"))?;
        symbol(s)?;
        let action = match v {
            "y" => "--enable",
            "m" => "--module",
            "n" => "--disable",
            _ => "--set-val",
        };
        out.push_str(&format!(
            "scripts/config --file .config {action} {}",
            quote(s)
        ));
        if action == "--set-val" {
            out.push(' ');
            out.push_str(&quote(v));
        }
        out.push('\n');
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_disconnected_usb_filesystems_zram() {
        let out = protect(
            "CONFIG_EXT4_FS=y\n# CONFIG_USB_UAS is not set\nCONFIG_ZRAM=n\n",
            &[],
        )
        .unwrap();
        let values = states(&out);
        assert_eq!(values["EXT4_FS"], "y");
        assert_eq!(values["USB_UAS"], "m");
        assert_eq!(values["ZRAM"], "m");
        verify(&out, &[], &["EXT4_FS".into()]).unwrap();
        assert!(verify(
            &out.replace("CONFIG_USB_STORAGE=m", "CONFIG_USB_STORAGE=n"),
            &[],
            &[]
        )
        .is_err());
        assert_eq!(out, protect(&out, &[]).unwrap());
    }
    #[test]
    fn extra_keep_and_fragment_validation() {
        assert!(protect("", &["bad;command".into()]).is_err());
        assert!(fragment_commands("USB=y X86_NATIVE_CPU=y")
            .unwrap()
            .contains("--enable 'USB'"));
        assert!(fragment_commands("BAD;X=y").is_err());
    }
}
