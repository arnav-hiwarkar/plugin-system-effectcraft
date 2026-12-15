//! Plugin package review through the shared Craft plugin kit (`craft-plugin-review`): one private
//! package per session, imported from a file the user names, checked and described, and compared
//! with a test receipt line. Review only: nothing is installed, enabled or run, no permission is
//! granted, and the status always says `enabled: false`. EffectCraft keeps no plugin runtime of
//! its own; the retired WebAssembly loader, Plug-in Library and effect helpers have no fallback.

use craft_plugin_review::Status;
use craft_plugin_review::glow::MAX_PACKAGE_BYTES;
use serde_json::{Value, json};

use super::{CommandSpec, always, bad, str_p};
use crate::{Result, Session, cmd};

/// What every reply says, so no frontend presents a review as an installation.
const REVIEW_ONLY: &str = "Review only: the package is not installed or enabled, and nothing in it runs.";

impl Session {
    /// Review a package's bytes. Every attempt replaces the previous review, even when the new
    /// package is invalid.
    pub fn plugin_review_import(&mut self, bytes: &[u8]) -> std::result::Result<Status, String> {
        self.plugin_review.import(bytes)
    }

    /// Compare the reviewed package with one test receipt line (replaces the last comparison).
    pub fn plugin_review_compare(&mut self, line: &str) -> std::result::Result<Status, String> {
        self.plugin_review.compare(line)
    }

    /// The package under review, if any.
    pub fn plugin_review_status(&self) -> Option<Status> {
        self.plugin_review.status()
    }

    /// Forget the package under review.
    pub fn plugin_review_clear(&mut self) {
        self.plugin_review.clear();
    }
}

fn reply(status: Option<Status>) -> Result<Value> {
    Ok(json!({"status": status, "enabled": false, "note": REVIEW_ONLY}))
}

/// `plugin.review.import {path}`: read one package file (at most the kit's package limit) and
/// review it. A failed read or an invalid package also clears the previous review.
fn import(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "plugin.review.import";
    let path = str_p(p, "path").ok_or_else(|| bad(C, "missing `path` (a plugin package file)"))?;
    let bytes = match s.services.read_file_bounded(path, MAX_PACKAGE_BYTES as u64) {
        Ok(b) => b,
        Err(e) => {
            s.plugin_review_clear();
            return Err(bad(C, format!("cannot read {path}: {e}")));
        }
    };
    let status = s.plugin_review_import(&bytes).map_err(|e| bad(C, e))?;
    reply(Some(status))
}

/// `plugin.review.compare {line}`: compare the reviewed package with a test receipt line.
fn compare(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "plugin.review.compare";
    let line = str_p(p, "line").ok_or_else(|| bad(C, "missing `line` (a test receipt line)"))?;
    let status = s.plugin_review_compare(line).map_err(|e| bad(C, e))?;
    reply(Some(status))
}

fn status(s: &mut Session, _: &Value) -> Result<Value> {
    reply(s.plugin_review_status())
}

fn clear(s: &mut Session, _: &Value) -> Result<Value> {
    s.plugin_review_clear();
    reply(None)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            journal: false,
            ..cmd!(
                "plugin.review.import",
                "Review Plugin Package...",
                [],
                None,
                "{path (a plugin package file)} → {status: {id, version, digest, schema, finishes, comparison, enabled: false}, enabled: false, note}: reviews the package only; nothing is installed, enabled or run",
                always,
                import
            )
        },
        CommandSpec {
            journal: false,
            ..cmd!(
                "plugin.review.compare",
                "Compare Plugin Test Receipt",
                [],
                None,
                "{line (one test receipt line)} → {status (comparison: Invalid | Mismatch | Match), enabled: false, note}",
                always,
                compare
            )
        },
        crate::query!("plugin.review.status", "Plugin Review Status", "{} → {status: {...} | null, enabled: false, note}", status),
        CommandSpec {
            journal: false,
            ..cmd!("plugin.review.clear", "Clear Plugin Review", [], None, "{} → {status: null, enabled: false, note}", always, clear)
        },
    ]
}
