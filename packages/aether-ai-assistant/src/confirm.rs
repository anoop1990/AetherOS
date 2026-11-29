// SPDX-License-Identifier: Apache-2.0
//! Single-use, expiring confirmation tokens for privileged changes.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::actions::ApplyAction;

pub const CONFIRM_TTL: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmError {
    NotFound,
    Expired,
}

pub struct ConfirmationStore {
    ttl: Duration,
    pending: HashMap<String, (ApplyAction, Instant)>,
}

impl ConfirmationStore {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            pending: HashMap::new(),
        }
    }

    /// Store `action` and return an unguessable 128-bit id.
    ///
    /// # Panics
    ///
    /// Panics if the operating system cannot supply random bytes. Issuing a
    /// guessable confirmation id would be worse than stopping.
    pub fn issue(&mut self, action: ApplyAction, now: Instant) -> String {
        self.pending.retain(|_, (_, expires)| *expires >= now);
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("operating system randomness is available");
        let id = bytes.iter().fold(String::new(), |mut hex, b| {
            use std::fmt::Write;
            let _ = write!(hex, "{b:02x}");
            hex
        });
        self.pending.insert(id.clone(), (action, now + self.ttl));
        id
    }

    /// Consume the id. It is removed whether or not it has expired.
    pub fn take(&mut self, id: &str, now: Instant) -> Result<ApplyAction, ConfirmError> {
        let (action, expires) = self.pending.remove(id).ok_or(ConfirmError::NotFound)?;
        if now > expires {
            return Err(ConfirmError::Expired);
        }
        Ok(action)
    }
}
