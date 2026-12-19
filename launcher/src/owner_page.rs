//! The desktop launcher is intentionally local/offline only. This module contains no
//! Microsoft sign-in UI or account-ownership checks.
use super::*;

impl Launcher {
    /// No account gate is used by the desktop launcher.
    pub(crate) fn owner_shown(&self) -> Option<bool> {
        None
    }
}
