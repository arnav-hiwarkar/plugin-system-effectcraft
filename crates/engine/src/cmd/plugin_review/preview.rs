//! Layer pixels the private previews of one grant share.
//!
//! Lifetime: one [`PreviewLayers`] is made at Enable with its [`super::LayerGrant`] and lives at
//! most as long as the grant and the preview workers it started. It is memory only, never the
//! session's layer cache, the disk cache or any other store, and it is emptied once the grant is
//! stale or cancelled (an edit, undo, redo, selection or camera change, a re-import, Cancel or
//! Apply).
//!
//! What it reuses: processed layer buffers keyed by the renderer's content keys, so a layer the
//! package does not touch renders once per granted frame and the reviewed layer's source pixels
//! are reused while only the package's controls change. Keys hash every value that reaches a
//! layer's pixels, so a changed control, operation, frame or preview size never meets an older
//! buffer.
//!
//! It also keeps the camera samples Follow takes across the anchor span. They depend only on the
//! grant's frozen target and bound camera, never on the package's controls, so later previews of
//! the grant reuse them instead of evaluating the camera again. A render that was stopped keeps
//! none.
//!
//! Limits: at most [`PreviewLayers::BUDGET`] bytes (least recently used buffers go first). One
//! render holds it at a time; a render that starts while another holds it renders without it,
//! with the same pixels. Inserts are gated by the render's stop flag, so a render interrupted
//! mid-read never keeps a buffer made without its footage. Different render options, another
//! footage source or a footage reload replace it with an empty one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use effectcraft_render::{FootageSource, LayerCache, RenderOpts};

use super::camera::CameraSample;

/// What a kept buffer was rendered against besides the project, which the grant freezes.
pub(super) struct Inputs {
    opts: String,
    footage: Weak<dyn FootageSource>,
    reloads: u64,
}

impl PartialEq for Inputs {
    fn eq(&self, other: &Self) -> bool {
        self.opts == other.opts && self.reloads == other.reloads && Weak::ptr_eq(&self.footage, &other.footage)
    }
}

impl Inputs {
    /// None when the options cannot be described: such a render keeps nothing.
    pub(super) fn of(opts: &RenderOpts, footage: &Arc<dyn FootageSource>, reloads: &std::sync::atomic::AtomicU64) -> Option<Self> {
        Some(Inputs { opts: serde_json::to_string(opts).ok()?, footage: Arc::downgrade(footage), reloads: reloads.load(Ordering::Relaxed) })
    }
}

#[derive(Default)]
pub(super) struct PreviewLayers {
    layers: Mutex<Option<(Inputs, LayerCache)>>,
    follow: Mutex<Option<Vec<CameraSample>>>,
}

/// One render's exclusive hold on the shared buffers.
pub(super) struct Lease<'a>(MutexGuard<'a, Option<(Inputs, LayerCache)>>);

impl Lease<'_> {
    pub(super) fn cache(&self) -> Option<&LayerCache> {
        self.0.as_ref().map(|(_, cache)| cache)
    }

    /// Let go of every buffer: the grant no longer holds.
    pub(super) fn forget(mut self) {
        *self.0 = None;
    }
}

impl PreviewLayers {
    /// The most pixel bytes one grant keeps.
    pub(super) const BUDGET: usize = 64 << 20;

    /// Hold the buffers for one render against `inputs`, unless another render holds them.
    pub(super) fn lease(&self, inputs: Option<Inputs>, stop: &Arc<AtomicBool>) -> Option<Lease<'_>> {
        let inputs = inputs?;
        let mut slot = self.layers.try_lock().ok()?;
        if slot.as_ref().is_none_or(|(kept, _)| *kept != inputs) {
            *slot = Some((inputs, LayerCache::new(Self::BUDGET)));
        }
        if let Some((_, cache)) = slot.as_ref() {
            cache.set_gate(Some(stop.clone()));
        }
        Some(Lease(slot))
    }

    /// Let go of the kept camera samples now, and of every buffer now or when the render
    /// holding them finishes.
    pub(super) fn forget(&self) {
        *self.follow.lock().unwrap_or_else(PoisonError::into_inner) = None;
        if let Ok(mut slot) = self.layers.try_lock() {
            *slot = None;
        }
    }

    /// The camera samples Follow took for this grant, when an earlier render kept them.
    pub(super) fn follow(&self) -> Option<Vec<CameraSample>> {
        self.follow.lock().ok()?.clone()
    }

    /// Keep Follow's samples for later renders of this grant, unless `stopped` already holds.
    pub(super) fn keep_follow(&self, frames: &[CameraSample], stopped: &dyn Fn() -> bool) {
        if let Ok(mut slot) = self.follow.lock()
            && !stopped()
        {
            *slot = Some(frames.to_vec());
        }
    }
}

#[derive(Clone)]
pub(super) struct RenderContext {
    nested: bool,
    shadows: bool,
    footage: Weak<dyn FootageSource>,
    expressions: Option<Weak<dyn effectcraft_render::ExprHost>>,
    reloads: u64,
}

impl RenderContext {
    pub(super) fn capture(session: &crate::Session) -> Self {
        Self {
            nested: session.prefs.general.switches_affect_nested_comps,
            shadows: session.prefs.three_d.realtime_shadows,
            footage: Arc::downgrade(&session.footage),
            expressions: session.expr.as_ref().map(Arc::downgrade),
            reloads: session.footage_reloads.load(Ordering::Acquire),
        }
    }
}

impl PartialEq for RenderContext {
    fn eq(&self, other: &Self) -> bool {
        self.nested == other.nested
            && self.shadows == other.shadows
            && self.reloads == other.reloads
            && self.footage.ptr_eq(&other.footage)
            && match (&self.expressions, &other.expressions) {
                (None, None) => true,
                (Some(a), Some(b)) => a.ptr_eq(b),
                _ => false,
            }
    }
}
