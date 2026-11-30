// SPDX-License-Identifier: Apache-2.0
//! APT channel switching. The channel name is validated, and the repository URL and
//! keyring come only from the local brand file, so a server cannot point a device at
//! an arbitrary repository.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::payload::is_slug;

pub const BRAND_FILE: &str = "/usr/share/aetheros/brand.json";
pub const CHANNEL_FILE: &str = "/etc/apt/sources.list.d/aetheros-channel.sources";
const KEYRING_DIR: &str = "/usr/share/keyrings/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel(String);

impl Channel {
    pub fn parse(name: &str) -> Result<Self, ChannelError> {
        let ok =
            matches!(name, "canary" | "stable") || name.strip_prefix("oem-").is_some_and(is_slug);
        if ok {
            Ok(Self(name.to_string()))
        } else {
            Err(ChannelError::Invalid(name.chars().take(64).collect()))
        }
    }

    pub fn as_suite(&self) -> &str {
        &self.0
    }
}

/// Repository location from the brand file (`apt` section of `brand.json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandApt {
    pub channel_base_url: String,
    pub keyring_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    Invalid(String),
    Brand(String),
    NotRoot,
    Unsafe(String),
    Io(String),
}

impl std::fmt::Display for ChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(n) => write!(f, "channel {n:?} is not canary, stable or oem-<slug>"),
            Self::Brand(e) => write!(f, "brand repository settings are unsafe: {e}"),
            Self::NotRoot => write!(f, "only root may change the APT channel"),
            Self::Unsafe(e) => write!(f, "refusing to write the channel file: {e}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for ChannelError {}

impl BrandApt {
    /// Check the URL and keyring path. Defence in depth: the brand file is root-owned, but it is still validated.
    pub fn validate(&self) -> Result<(), ChannelError> {
        let url = &self.channel_base_url;
        let rest = url
            .strip_prefix("https://")
            .ok_or_else(|| ChannelError::Brand("URL must be https".into()))?;
        let host = rest.split('/').next().unwrap_or("");
        let plain = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
            && rest.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~' | b'/')
            });
        if !plain {
            return Err(ChannelError::Brand(
                "URL has userinfo, spaces or unsupported characters".into(),
            ));
        }
        let keyring_ok = self
            .keyring_path
            .strip_prefix(KEYRING_DIR)
            .is_some_and(|name| {
                !name.is_empty()
                    && name.len() <= 128
                    && name
                        .bytes()
                        .next()
                        .is_some_and(|b| b.is_ascii_alphanumeric())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
                    && std::path::Path::new(name)
                        .extension()
                        .is_some_and(|e| e == "gpg" || e == "asc")
            });
        if !keyring_ok {
            return Err(ChannelError::Brand(
                "keyring must be a file directly in /usr/share/keyrings".into(),
            ));
        }
        Ok(())
    }

    /// Read the `apt` section from the brand file written by the theme builder.
    pub fn from_brand_json(text: &str) -> Result<Self, ChannelError> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| ChannelError::Brand(e.to_string()))?;
        let apt = &v["apt"];
        let b = Self {
            channel_base_url: apt["channel_base_url"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            keyring_path: apt["keyring_path"].as_str().unwrap_or_default().to_string(),
        };
        b.validate()?;
        Ok(b)
    }
}

fn stanza(channel: &Channel, brand: &BrandApt) -> String {
    format!(
        "# Managed by aether-agent. Do not edit.\nTypes: deb\nURIs: {}\nSuites: {}\nComponents: main\nSigned-By: {}\n",
        brand.channel_base_url,
        channel.as_suite(),
        brand.keyring_path
    )
}

/// Atomically write the channel file (mode 0644). `euid` must be 0.
pub fn write_channel(
    target: &Path,
    channel: &Channel,
    brand: &BrandApt,
    euid: u32,
) -> Result<(), ChannelError> {
    if euid != 0 {
        return Err(ChannelError::NotRoot);
    }
    brand.validate()?;
    if let Ok(meta) = fs::symlink_metadata(target)
        && !meta.is_file()
    {
        return Err(ChannelError::Unsafe(format!(
            "{} is not a regular file",
            target.display()
        )));
    }
    let dir = target
        .parent()
        .ok_or_else(|| ChannelError::Unsafe("no parent directory".into()))?;
    fs::create_dir_all(dir).map_err(|e| ChannelError::Io(e.to_string()))?;
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ChannelError::Unsafe("bad file name".into()))?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&tmp)
        .map_err(|e| ChannelError::Io(e.to_string()))?;
    let result = file
        .write_all(stanza(channel, brand).as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&tmp, target));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(ChannelError::Io(e.to_string()));
    }
    Ok(())
}

/// The suite named by a channel file's text, if any.
pub fn current_suite_from_text(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("Suites:"))
        .map(|v| v.trim().to_string())
}

/// The suite currently configured in `target`, or `None` when there is no valid channel file.
pub fn current_suite(target: &Path) -> Option<String> {
    let text = fs::read_to_string(target).ok()?;
    current_suite_from_text(&text).filter(|s| Channel::parse(s).is_ok())
}
