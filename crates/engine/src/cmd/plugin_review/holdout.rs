use super::{LayerGrant, LayerLook, LayerTarget, Session, Settings, StrokePoint, reviewed_controls};
use craft_plugin_review::recipe::{Holdout, Pack};
use std::{collections::VecDeque, sync::Arc};

pub struct BrushBoard {
    pack: Pack,
    blank: Holdout,
    current: Holdout,
    undo: VecDeque<Holdout>,
}

impl Session {
    pub fn plugin_layer_brushes(&self, grant: &LayerGrant) -> Result<Option<BrushBoard>, String> {
        let target = self.plugin_grant_target(grant)?;
        if !matches!(grant.inner.check(&self.plugin_review, &target)?, Settings::Beacon { .. }) {
            return Ok(None);
        }
        let Some(pack) = grant.inner.brushes(&self.plugin_review, &target)? else { return Ok(None) };
        let comp = target.project.comp(target.comp).ok_or("The composition is gone.")?;
        let layer = comp.layer(target.layer).ok_or("The layer is gone.")?;
        let size = effectcraft_render::effect_bounds(&target.project, comp, layer).0;
        let blank = Holdout::new(size).map_err(|_| "The layer has no paintable area.")?;
        Ok(Some(BrushBoard { pack, current: blank.clone(), blank, undo: VecDeque::new() }))
    }

    pub(super) fn validate_layer_look(&self, grant: &LayerGrant, target: &LayerTarget, look: &LayerLook) -> Result<(), String> {
        reviewed_controls(grant.inner.check(&self.plugin_review, target)?, look)?;
        if let Settings::Formation(layout) = look.settings {
            match (&grant.mesh, look.solids.form) {
                (Some(mesh), super::Form::Mesh(n)) if mesh.triangles().len() == usize::from(n) => {}
                (Some(_), _) | (None, super::Form::Mesh(_)) => return Err("Review the geometry and enable again.".into()),
                _ => {}
            }
            look.solids.validate(layout.shape, layout.count)?;
            if grant.uses_camera() {
                look.camera.validate()?;
            }
        }
        if look.holdout.is_some() && (!matches!(look.settings, Settings::Beacon { .. }) || grant.inner.brushes(&self.plugin_review, target)?.is_none()) {
            return Err("Choose a Beacon with a brush pack to paint the holdout.".into());
        }
        Ok(())
    }
}

impl BrushBoard {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.pack.brushes().iter().map(|brush| brush.name())
    }

    pub fn plane(&self) -> ([usize; 2], &[u8]) {
        let mask = self.current.mask();
        ([mask.width(), mask.height()], mask.data())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn paint(&mut self, look: &mut LayerLook, index: usize, stroke: &[StrokePoint]) -> Result<(), String> {
        let brush = self.pack.brushes().get(index).ok_or("Choose a brush from the reviewed pack.")?;
        let mut next = self.current.clone();
        next.stroke(brush, stroke).map_err(|e| format!("Stroke refused. {e:?}"))?;
        if self.undo.len() == 16 {
            self.undo.pop_front();
        }
        self.undo.push_back(std::mem::replace(&mut self.current, next));
        look.holdout = Some(Arc::from(self.current.encode()));
        Ok(())
    }

    pub fn undo(&mut self, look: &mut LayerLook) {
        if let Some(previous) = self.undo.pop_back() {
            self.current = previous;
            look.holdout = (self.current != self.blank).then(|| Arc::from(self.current.encode()));
        }
    }

    pub fn clear(&mut self, look: &mut LayerLook) {
        self.current.clone_from(&self.blank);
        self.undo.clear();
        look.holdout = None;
    }
}
