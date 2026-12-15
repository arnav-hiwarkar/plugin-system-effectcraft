//! # effectcraft-helper-host (L3)
//!
//! EffectCraft's side of the **hardware video helper** ([`video`], `docs/video-helper-protocol.md`):
//! a separate program, found only next to the executable, that encodes video on the GPU. Its
//! native code runs in its own process: if it crashes or hangs, EffectCraft stops it and the job
//! fails with an error; a helper that keeps stopping is turned off ([`blocklist`]).
//!
//! Third-party effect helpers are retired: effects from outside the app come only from the Craft
//! plugin kit. This crate registers no effects and finds no program in a user folder. It is safe
//! Rust (`unsafe_code = "forbid"`, like the rest of the workspace) and opens no network connection.
//!
//! Native only: on wasm32 the crate is empty (there are no processes to start).

#![cfg(not(target_arch = "wasm32"))]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod blocklist;
pub mod frames;
pub mod protocol;
pub mod video;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// A poisoned lock still holds usable state (the block list, a helper's pipe).
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
