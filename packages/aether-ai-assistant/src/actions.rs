// SPDX-License-Identifier: Apache-2.0
//! The closed set of system settings the assistant may change, with their bounds.
//!
//! The assistant can only name a setting from this list. Values are integers
//! checked against the range, so no free-form text reaches the privileged helper.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    JournalRetentionDays,
    VmSwappiness,
}

impl Setting {
    pub fn name(self) -> &'static str {
        match self {
            Self::JournalRetentionDays => "journal.retention_days",
            Self::VmSwappiness => "vm.swappiness",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "journal.retention_days" => Some(Self::JournalRetentionDays),
            "vm.swappiness" => Some(Self::VmSwappiness),
            _ => None,
        }
    }

    /// Inclusive bounds for the value.
    pub fn range(self) -> (u32, u32) {
        match self {
            Self::JournalRetentionDays => (1, 365),
            Self::VmSwappiness => (0, 100),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyAction {
    pub setting: Setting,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionError(pub String);

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ActionError {}

impl ApplyAction {
    pub fn parse(name: &str, value: i64) -> Result<Self, ActionError> {
        let setting = Setting::parse(name)
            .ok_or_else(|| ActionError(format!("setting {name:?} is not allowed")))?;
        let (lo, hi) = setting.range();
        let value = u32::try_from(value)
            .ok()
            .filter(|v| (lo..=hi).contains(v))
            .ok_or_else(|| {
                ActionError(format!("{} must be between {lo} and {hi}", setting.name()))
            })?;
        Ok(Self { setting, value })
    }

    /// Arguments passed to `aether-ai-helper` after its path.
    pub fn helper_args(&self) -> Vec<String> {
        vec![
            "apply".into(),
            self.setting.name().into(),
            self.value.to_string(),
        ]
    }

    pub fn describe(&self) -> String {
        format!("Set {} to {}", self.setting.name(), self.value)
    }
}
