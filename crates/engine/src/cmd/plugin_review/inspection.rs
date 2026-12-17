//! One desktop consent, one in-memory report. Only the SDK's borrowed Item
//! slice and canvas size cross the metadata boundary.
use super::LayerTarget;
use crate::{Session, VertexRef};
use craft_plugin_review::{
    inspection::{Item, MAX_ITEMS, MAX_LABEL_BYTES, Report},
    library::Host,
    tool::{Command, ToolOffer},
};
use effectcraft_project::{ItemId, LayerId, Uid};

#[derive(Clone, PartialEq)]
pub(super) struct Target {
    pub(super) scene: LayerTarget,
    vertices: Vec<VertexRef>,
    props: Vec<(LayerId, Uid)>,
    project_selection: Vec<ItemId>,
}

pub struct Inspection {
    offer: ToolOffer,
    target: Target,
    report: Option<Report>,
}

pub struct Page<'a> {
    pub checked: usize,
    pub count: usize,
    pub layer: Option<(usize, &'a str)>,
    pub issue: Option<&'a str>,
}

impl Session {
    pub(crate) fn private_composition_package(&self) -> bool {
        self.plugin_review.tool_offer(Host::EffectCraft).is_ok_and(|offer| matches!(offer.tool.command, Command::Inspect(_) | Command::RemoveMarker { .. }))
    }

    pub fn inspection_package(&self) -> bool {
        self.plugin_review.tool_offer(Host::EffectCraft).is_ok_and(|offer| matches!(offer.tool.command, Command::Inspect(_)))
    }

    pub(crate) fn inspection_selection_fits(&self) -> bool {
        let s = &self.state;
        [s.selected_layers.len(), s.selected_keys.len(), s.selected_vertices.len(), s.selected_props.len(), s.project_selection.len()]
            .into_iter()
            .all(|n| n <= MAX_ITEMS)
    }

    pub(super) fn inspection_target(&self) -> Result<Target, String> {
        let s = &self.state;
        // scene_target snapshots the ordered selection. Bound those copies too.
        if !self.inspection_selection_fits() {
            return Err("Clear the large selection before reviewing this composition.".into());
        }
        Ok(Target {
            scene: self.scene_target()?,
            vertices: s.selected_vertices.clone(),
            props: s.selected_props.clone(),
            project_selection: s.project_selection.clone(),
        })
    }

    pub fn inspection_offer(&self) -> Result<Inspection, String> {
        let offer = self.plugin_review.tool_offer(Host::EffectCraft)?;
        let Command::Inspect(rules) = &offer.tool.command else { return Err("Choose an inspection package.".into()) };
        rules.validate()?;
        Ok(Inspection { offer, target: self.inspection_target()?, report: None })
    }
}

impl Inspection {
    pub fn composition(&self) -> u64 {
        self.target.scene.comp.0
    }

    pub fn checks(&self) -> Vec<String> {
        let Command::Inspect(rules) = &self.offer.tool.command else { return Vec::new() };
        let mut checks = Vec::new();
        for (enabled, name) in
            [(rules.duplicate_names, "Duplicate names"), (rules.empty_names, "Empty names"), (rules.hidden, "Hidden layers"), (rules.locked, "Locked layers")]
        {
            if enabled {
                checks.push(name.to_owned());
            }
        }
        if rules.max_items > 0 {
            checks.push(format!("Over {} layers", rules.max_items));
        }
        if rules.max_pixels > 0 {
            checks.push(format!("Over {} pixels", rules.max_pixels));
        }
        checks
    }

    fn current(&self, session: &Session) -> Result<Target, String> {
        let current = session.inspection_target()?;
        if current != self.target || !self.offer.is_current(&session.plugin_review) || session.plugin_review_status().as_ref() != Some(&self.offer.status) {
            return Err("Composition, selection, playhead or package changed. Review again.".into());
        }
        Ok(current)
    }

    /// Only called on an explicit Inspect click. Spend the ticket before publishing.
    pub fn inspect(&mut self, session: &Session) -> Result<(), String> {
        if session.command_gate.is_some() || self.report.is_some() {
            return Err("Review again and choose Inspect on the desktop.".into());
        }
        let current = self.current(session)?;
        let Command::Inspect(rules) = &self.offer.tool.command else { return Err("Choose an inspection package.".into()) };
        let grant = session.plugin_review.enable_tool(&self.offer, self.target.clone())?;
        let ticket = grant.begin(&session.plugin_review, &current)?;
        let comp = session.active_comp().ok_or("Open a composition.")?;
        if comp.layers.len() > MAX_ITEMS {
            return Err(format!("Inspection supports at most {MAX_ITEMS} layers. No partial results."));
        }
        let mut items = Vec::with_capacity(comp.layers.len());
        let mut remaining = MAX_LABEL_BYTES;
        for layer in &comp.layers {
            if ticket.is_cancelled() {
                return Err("Inspection cancelled.".into());
            }
            remaining = remaining.checked_sub(layer.name.len()).ok_or("Layer names exceed 4 MiB. No partial results.")?;
            items.push(Item { label: &layer.name, visible: layer.switches.video, locked: layer.switches.locked });
        }
        let report = rules.inspect([comp.width, comp.height], &items, || ticket.is_cancelled())?;
        grant.finish(&session.plugin_review, &self.current(session)?, &ticket)?;
        self.report = Some(report);
        Ok(())
    }

    /// Resolve one display name locally, only while the reviewed stack is current.
    pub fn page<'a>(&'a self, session: &Session, cursor: usize) -> Result<Option<Page<'a>>, String> {
        self.current(session)?;
        let Some(report) = &self.report else { return Ok(None) };
        let finding = report.findings.get(cursor);
        if finding.is_none() && !report.findings.is_empty() {
            return Err("Choose a finding in this report.".into());
        }
        let layer = if let Some(index) = finding.and_then(|f| f.index) {
            let layer = self.target.scene.project.comp(self.target.scene.comp).and_then(|c| c.layers.get(index)).ok_or("Missing inspected layer.")?;
            Some((index + 1, layer.name.as_str()))
        } else {
            None
        };
        Ok(Some(Page { checked: report.checked, count: report.findings.len(), layer, issue: finding.map(|f| f.message.as_str()) }))
    }
}
