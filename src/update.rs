//! Updates from GitHub Releases.
//!
//! The app looks for a newer release, shows a notification and, when the user
//! agrees, replaces its own file and restarts. Windows allows renaming a
//! running program, so the old file is moved aside and removed at next start.
use crate::db::{e2s, Res};
use crate::i18n::{tr, trf};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The number of github.com/ONCExDEV/kassasystem. Unlike the name it survives renaming.
pub const REPO: u32 = 1494271203;
pub const ASSET: &str = "KassaSystem.exe";
pub const VERSION: &str = match option_env!("KASSA_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Update {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub sha256: String,
}

pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut p = v.trim().trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let out = (p.next()??, p.next()??, p.next()??);
    p.next().is_none().then_some(out)
}

/// Reads GitHub's "latest release" answer. None if it is not newer.
pub fn from_release(json: &Value, current: &str) -> Option<Update> {
    let version = json["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if parse_version(&version)? <= parse_version(current)? {
        return None;
    }
    let asset = json["assets"].as_array()?.iter().find(|a| a["name"] == ASSET)?;
    Some(Update {
        version,
        notes: json["body"].as_str().unwrap_or("").trim().to_string(),
        url: asset["browser_download_url"].as_str()?.to_string(),
        sha256: asset["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase(),
    })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(600)))
        .user_agent("KassaSystem")
        .build()
        .into()
}

pub fn check() -> Res<Option<Update>> {
    let url = std::env::var("KASSA_UPDATE_URL").unwrap_or_else(|_| format!("https://api.github.com/repositories/{REPO}/releases/latest"));
    let text = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| trf("Could not check for updates: {0}", &[&e.to_string()]))?;
    Ok(from_release(&serde_json::from_str(&text).map_err(e2s)?, VERSION))
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Puts checked bytes in place of the program file.
pub fn replace_program(exe: &Path, data: &[u8], sha256: &str) -> Res<()> {
    let actual: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    if actual != sha256 || !data.starts_with(b"MZ") {
        return Err(tr("The download is damaged. Try again later."));
    }
    let (new, old) = (sibling(exe, ".new"), sibling(exe, ".old"));
    std::fs::write(&new, data).map_err(|e| trf("Could not save the update: {0}", &[&e.to_string()]))?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(e2s)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(e2s(e));
    }
    Ok(())
}

/// Downloads and installs; the caller restarts the app afterwards.
pub fn install(u: &Update) -> Res<PathBuf> {
    let exe = std::env::current_exe().map_err(e2s)?;
    let data = agent()
        .get(&u.url)
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec())
        .map_err(|e| trf("Download failed: {0}", &[&e.to_string()]))?;
    replace_program(&exe, &data, &u.sha256)?;
    Ok(exe)
}

/// Removes what a previous update left behind.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        std::thread::spawn(move || {
            for _ in 0..10 {
                let old = sibling(&exe, ".old");
                if !old.exists() || std::fs::remove_file(old).is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_versions_are_offered() {
        let rel = |tag: &str| {
            json!({ "tag_name": tag, "body": "- note", "assets": [
                { "name": "other.exe" },
                { "name": ASSET, "browser_download_url": "https://x/y.exe", "digest": "sha256:ABC" }
            ]})
        };
        assert_eq!(from_release(&rel("v1.0.10"), "1.0.9").unwrap().version, "1.0.10");
        assert_eq!(from_release(&rel("v1.0.10"), "1.0.9").unwrap().sha256, "abc");
        assert!(from_release(&rel("v1.0.9"), "1.0.9").is_none());
        assert!(from_release(&rel("v0.9.9"), "1.0.0").is_none());
        assert!(from_release(&rel("nightly"), "1.0.0").is_none());
        assert!(from_release(&json!({ "tag_name": "v2.0.0", "assets": [] }), "1.0.0").is_none());
        assert!(from_release(&json!({ "message": "Not Found" }), "1.0.0").is_none());
    }

    #[test]
    fn damaged_download_never_replaces_the_program() {
        let dir = std::env::temp_dir().join(format!("kassa-upd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        std::fs::write(&exe, b"MZold").unwrap();
        assert!(replace_program(&exe, b"MZnew", "00").is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZold");
        let sum: String = Sha256::digest(b"MZnew").iter().map(|b| format!("{b:02x}")).collect();
        replace_program(&exe, b"MZnew", &sum).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"MZnew");
        assert_eq!(std::fs::read(sibling(&exe, ".old")).unwrap(), b"MZold");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
