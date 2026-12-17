use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use craft_plugin_review::card::CardGrant;
pub use craft_plugin_review::card::{CardOffer, Values};
use effectcraft_project::{
    GroupKind, ItemId, LayerSource, Project, Property, Uid, Value,
    essential::{self, ControlType, EgKind},
};
use effectcraft_render::{Backend, CancellableFootage, RenderOpts, Renderer};

use super::{LayerTarget, PreviewTask};
use crate::Session;

#[derive(Clone, Debug, PartialEq)]
pub struct Destination {
    pub id: u64,
    pub label: String,
    properties: Vec<Uid>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    target: LayerTarget,
    identity: u64,
    master: ItemId,
    pub label: String,
    pub headlines: Vec<Destination>,
    pub badges: Vec<Destination>,
}

#[derive(Clone, PartialEq)]
struct Binding {
    instance: Instance,
    headline: u64,
    badge: u64,
}

pub struct Permission {
    binding: Binding,
    grant: CardGrant<Binding>,
    digest: String,
    latest: Mutex<Option<Arc<()>>>,
}

impl Permission {
    pub fn cancel(&self) {
        self.grant.cancel();
    }
}

pub struct Preview {
    key: Arc<()>,
    values: Values,
    pub size: [usize; 2],
    pub pixels: Vec<u8>,
}

fn fixed(p: &Property) -> Result<(), String> {
    if !p.keys.is_empty() || p.expr.is_some() {
        return Err(format!("{} is animated or has an expression.", p.name));
    }
    Ok(())
}

impl Session {
    pub fn card_instance(&self) -> Result<Instance, String> {
        let target = self.plugin_layer_target()?;
        let project = &target.project;
        let parent = project.comp(target.comp).ok_or("Missing composition.")?;
        let layer = parent.layer(target.layer).ok_or("Missing instance.")?;
        let LayerSource::Comp { item } = layer.source else { return Err("Select a precomposition instance.".into()) };
        if item == target.comp || parent.layers.iter().filter(|l| l.id == layer.id).count() != 1 {
            return Err("The instance is recursive or ambiguous.".into());
        }
        let master = project.comp(item).ok_or("Missing source composition.")?;
        let eg = master.essential.as_ref().ok_or("Publish Source Text and a badge checkbox first.")?;
        let group = essential::group(layer).ok_or("Missing Essential Properties.")?;
        let identity = project.instance_ids.get(target.comp, target.layer).ok_or("Missing template instance identity.")?;
        let controls = eg.flat();
        let mut ids = HashSet::new();
        let mut uids = HashSet::new();
        let mut duplicate = false;
        layer.props.walk("", &mut |_, p| duplicate |= !uids.insert(p.uid));
        if duplicate {
            return Err("Ambiguous instance property identities.".into());
        }
        for c in &controls {
            if !ids.insert(c.id) || matches!(c.kind, EgKind::Mirror { .. }) && !matches!(eg.resolve(c.id).map(|m| &m.kind), Some(EgKind::Property { .. })) {
                return Err(format!("Duplicate or broken published control #{}.", c.id));
            }
        }
        let mut headlines = vec![];
        let mut badges = vec![];
        let mut refusals = vec![];
        for c in &controls {
            let EgKind::Property { layer: source, prop, links } = &c.kind else { continue };
            let (owner, p) = essential::source_prop(project, item, c).ok_or("A published source property is missing.")?;
            let list = match (essential::effective_type(c, p), &p.value) {
                (Some(ControlType::Text), Value::Text(_)) if owner.props.prop("text/sourceText").is_some_and(|text| text.uid == *prop) => &mut headlines,
                (Some(ControlType::Checkbox), Value::Bool(_)) => &mut badges,
                _ => continue,
            };
            let resolve = || -> Result<Destination, String> {
                let mut count = 0usize;
                owner.props.walk("", &mut |_, property| count += usize::from(property.uid == *prop));
                if count != 1 || master.layers.iter().filter(|l| l.id == *source).count() != 1 || c.as_type.is_some_and(|ty| !essential::can_show_as(p, ty)) {
                    return Err("Stale or ambiguous source property.".into());
                }
                if owner.switches.locked {
                    return Err("Source layer is locked.".into());
                }
                fixed(p)?;
                if !links.is_empty() {
                    return Err(format!("Also drives {:?}. Unlink these properties first.", links.iter().map(|l| (l.layer.0, l.prop)).collect::<Vec<_>>()));
                }
                if controls.iter().any(|other| other.id != c.id && other.kind.targets().contains(&(*source, *prop))) {
                    return Err("Another control also drives this property.".into());
                }
                let mut label = format!("{} #{} · layer {} / @{}", c.name, c.id, source.0, prop);
                let mut properties = vec![];
                for id in std::iter::once(c.id).chain(eg.mirrors_of(c.id)) {
                    let name = essential::match_id(id);
                    let mut matches = vec![];
                    group.walk("", &mut |_, p| {
                        if p.match_id == name {
                            matches.push(p)
                        }
                    });
                    let [slot] = matches.as_slice() else { return Err(format!("Missing or ambiguous instance property #{id}.")) };
                    fixed(slot)?;
                    if !essential::linkable(p, slot) || properties.contains(&slot.uid) {
                        return Err("Stale property type or identity.".into());
                    }
                    if parent.essential.as_ref().is_some_and(|e| e.driver_of(layer.id, slot.uid).is_some()) {
                        return Err("This instance property is also published or linked in the parent.".into());
                    }
                    if id != c.id {
                        label.push_str(&format!(" · mirror #{id}"));
                    }
                    properties.push(slot.uid);
                }
                Ok(Destination { id: c.id, label, properties })
            };
            match resolve() {
                Ok(d) => list.push(d),
                Err(e) => refusals.push(format!("{} #{} · {e}", c.name, c.id)),
            }
        }
        if headlines.is_empty() || badges.is_empty() {
            return Err(format!("Publish a static Source Text and Boolean checkbox on the source composition. {}", refusals.join(" ")));
        }
        let label = format!("{} #{} · comp {} · source {}", layer.name, layer.id.0, target.comp.0, item.0);
        Ok(Instance { target, identity, master: item, label, headlines, badges })
    }

    pub fn enable_card_instance(&self, offer: &CardOffer, instance: &Instance, headline: u64, badge: u64) -> Result<Permission, String> {
        let current = self.card_instance()?;
        if &current != instance || !current.headlines.iter().any(|d| d.id == headline) || !current.badges.iter().any(|d| d.id == badge) {
            return Err("Review the instance and both mappings again.".into());
        }
        let binding = Binding { instance: current, headline, badge };
        let grant = self.plugin_review.enable_card(offer, binding.clone())?;
        Ok(Permission { binding, grant, digest: offer.status.digest.clone(), latest: Mutex::new(None) })
    }

    fn current_card(&self, permission: &Permission) -> Result<Binding, String> {
        let current = Binding { instance: self.card_instance()?, headline: permission.binding.headline, badge: permission.binding.badge };
        permission.grant.check(&self.plugin_review, &current)?;
        Ok(current)
    }

    // The target includes Arc identity, revision, selection epoch, time and render inputs.
    // Published mappings cannot change in place while the snapshot is held.
    pub fn card_target_matches(&self, instance: &Instance) -> bool {
        self.plugin_layer_target().is_ok_and(|current| current == instance.target)
    }

    pub fn check_card_instance(&self, permission: &Permission) -> Result<(), String> {
        if !self.card_target_matches(&permission.binding.instance) {
            permission.cancel();
            return Err("The instance changed. Review again.".into());
        }
        permission.grant.check(&self.plugin_review, &permission.binding)
    }

    pub fn preview_card_instance(
        &self,
        permission: &Permission,
        values: &Values,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<PreviewTask<Preview>, String> {
        // Supersede even identical requests and even if validation or the render fails.
        let key = Arc::new(());
        *permission.latest.lock().map_err(|_| "Card review interrupted.")? = Some(key.clone());
        let binding = self.current_card(permission)?;
        let values = permission.grant.propose(&self.plugin_review, &binding, values)?;
        let cancelled = permission.grant.cancellation();
        let footage = self.review_footage();
        let expr = self.expr.clone();
        let comp = self.active_comp().ok_or("Missing composition.")?;
        let background = comp.background;
        let scale = (360.0 / f64::from(comp.width.max(comp.height).max(1))).min(1.0);
        let opts = self.render_opts(RenderOpts { scale, backend: Backend::Cpu, ..Default::default() });
        PreviewTask::start_reviewed(
            &permission.digest,
            move |stop| {
                let request = cancelled.for_request(stop.clone())?;
                let (_, project) = binding.stage(&values)?;
                if request.is_cancelled() {
                    return Err("Preview cancelled.".into());
                }
                let input = CancellableFootage { inner: footage.as_ref(), cancel: stop };
                let mut renderer = Renderer::new(&project, &input, opts);
                renderer.expr = expr.as_deref();
                let target = &binding.instance.target;
                let image = renderer.comp_frame_checked(target.comp, target.time)?;
                if request.is_cancelled() {
                    return Err("Preview cancelled.".into());
                }
                Ok(Preview { key, values, size: [image.width as usize, image.height as usize], pixels: image.to_rgba8_over(background) })
            },
            wake,
        )
    }

    pub fn apply_card_instance(&mut self, permission: Permission, preview: Preview) -> Result<(), String> {
        if !permission.latest.lock().map_err(|_| "Card review interrupted.")?.as_ref().is_some_and(|key| Arc::ptr_eq(key, &preview.key)) {
            return Err("Preview the current instance again.".into());
        }
        let binding = self.current_card(&permission)?;
        let (edit, _) = binding.stage(&preview.values)?;
        let current = self.current_card(&permission)?;
        permission.grant.finish_preview(&self.plugin_review, &current, &preview.values)?;
        self.edit("Fill Card Instance", None, |project, _| {
            *project = edit;
            Ok(())
        })
        .map_err(|e| e.to_string())
    }
}

impl Binding {
    fn stage(&self, values: &Values) -> Result<(Project, Project), String> {
        let target = &self.instance.target;
        let before = target.project.as_ref();
        let mut baseline = before.clone();
        essential::sync_project(before, &mut baseline);
        if !baseline.same_content(before) {
            return Err("The published controls or mirrors are out of sync. Repair them before previewing.".into());
        }
        let mut edit = before.clone();
        let layer = edit.comp_mut(target.comp).and_then(|c| c.layer_mut(target.layer)).ok_or("Missing instance.")?;
        let mut expected = essential::overridden(layer);
        let group = layer.props.sub_mut(essential::GROUP).ok_or("Missing Essential Properties.")?;
        for (choices, id, is_text) in [(&self.instance.headlines, self.headline, true), (&self.instance.badges, self.badge, false)] {
            let dest = choices.iter().find(|d| d.id == id).ok_or("Missing binding.")?;
            let mut original = None;
            let mut was_overridden = None;
            for &uid in &dest.properties {
                let slot = group.find_mut(uid).ok_or("Missing instance property.")?;
                let over = expected.contains(&uid);
                if original.as_ref().is_some_and(|v| v != &slot.value) || was_overridden.is_some_and(|v| v != over) {
                    return Err(format!("Conflicting mirror for {}.", dest.label));
                }
                was_overridden = Some(over);
                let old = slot.value.clone();
                match (&mut slot.value, is_text) {
                    (Value::Text(text), true) => {
                        if !text.is_uniform() || !text.paragraphs.is_empty() {
                            return Err("Use uniform text without paragraph overrides.".into());
                        }
                        if effectcraft_text::resolve(&text.font, &text.style).missing {
                            return Err(format!("Missing font · {}", text.font));
                        }
                        text.set_text(&values.headline);
                    }
                    (Value::Bool(badge), false) => *badge = values.badge,
                    _ => return Err("The property type changed.".into()),
                }
                if !over && old != slot.value {
                    expected.push(uid)
                }
                original = Some(old);
            }
        }
        if edit.same_content(before) {
            return Err("These values already match the instance.".into());
        }
        let mut staged = edit.clone();
        effectcraft_project::styles::sync_global_light(before, &mut staged);
        essential::sync_project(before, &mut staged);
        if !crate::warp::invalidate(before, &mut staged).is_empty()
            || !crate::camera_track::invalidate(before, &mut staged).is_empty()
            || !crate::roto::sync(before, &mut staged).is_empty()
        {
            return Err("This change would invalidate other layer analyses.".into());
        }
        let mut allowed = edit.clone();
        let group = allowed
            .comp_mut(target.comp)
            .and_then(|c| c.layer_mut(target.layer))
            .and_then(|l| l.props.sub_mut(essential::GROUP))
            .ok_or("Missing properties.")?;
        let GroupKind::Essential { overridden } = &mut group.kind else { return Err("Missing override table.".into()) };
        let mut actual = staged.comp(target.comp).and_then(|c| c.layer(target.layer)).map(essential::overridden).ok_or("Missing staged instance.")?;
        overridden.clone_from(&actual);
        actual.sort_unstable();
        expected.sort_unstable();
        if expected != actual || !allowed.same_content(&staged) {
            return Err("Synchronizing the instance would change other properties. Check published links.".into());
        }
        Ok((edit, staged))
    }
}

#[cfg(test)]
mod tests;
