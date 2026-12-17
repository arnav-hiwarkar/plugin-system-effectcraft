use super::inspection::Target;
use crate::{EngineError, Session};
use craft_plugin_review::{
    inspection::MAX_ITEMS,
    library::Host,
    tool::{Command, Ticket, ToolGrant, ToolOffer},
};
use effectcraft_project::{Marker, Node, PropGroup};
use effectcraft_time::Tick;

pub struct Cleanup {
    offer: ToolOffer,
    target: Target,
    enabled: Option<Enabled>,
}

struct Enabled {
    grant: ToolGrant<Target>,
    ticket: Ticket,
    choices: Choices,
}

enum Choices {
    Browse(Vec<usize>),
    Preview(usize),
}

pub enum Page<'a> {
    Consent { composition: u64, prefix: &'a str },
    Browse { count: usize, number: usize, marker: &'a Marker },
    Preview { number: usize, marker: &'a Marker },
}

impl Session {
    pub fn cleanup_package(&self) -> bool {
        self.plugin_review.tool_offer(Host::EffectCraft).is_ok_and(|offer| matches!(offer.tool.command, Command::RemoveMarker { .. }))
    }

    pub fn cleanup_offer(&self) -> Result<Cleanup, String> {
        let offer = self.plugin_review.tool_offer(Host::EffectCraft)?;
        offer.tool.command.validate()?;
        if !matches!(offer.tool.command, Command::RemoveMarker { .. }) {
            return Err("Choose a marker removal package.".into());
        }
        Ok(Cleanup { offer, target: self.inspection_target()?, enabled: None })
    }
}

impl Cleanup {
    fn current(&self, session: &Session) -> Result<Target, String> {
        let current = session.inspection_target()?;
        if session.command_gate.is_some()
            || current != self.target
            || !self.offer.is_current(&session.plugin_review)
            || session.plugin_review_status().as_ref() != Some(&self.offer.status)
        {
            return Err("Review the current composition and package again on the desktop.".into());
        }
        if let Some(enabled) = &self.enabled {
            enabled.grant.check(&session.plugin_review, &current)?;
            if enabled.ticket.is_cancelled() {
                return Err("Marker removal cancelled.".into());
            }
        }
        Ok(current)
    }

    fn prefix(&self) -> Result<&str, String> {
        let Command::RemoveMarker { prefix } = &self.offer.tool.command else { return Err("Missing marker prefix.".into()) };
        Ok(prefix)
    }

    pub fn enable(&mut self, session: &Session) -> Result<(), String> {
        let current = self.current(session)?;
        if self.enabled.is_some() {
            return Err("Already enabled.".into());
        }
        let grant = session.plugin_review.enable_tool(&self.offer, self.target.clone())?;
        let ticket = grant.begin(&session.plugin_review, &current)?;
        let indices = candidates(&current, self.prefix()?, &ticket)?;
        self.enabled = Some(Enabled { grant, ticket, choices: Choices::Browse(indices) });
        Ok(())
    }

    pub fn page(&self, session: &Session, cursor: usize) -> Result<Page<'_>, String> {
        self.current(session)?;
        let scene = &self.target.scene;
        let Some(enabled) = &self.enabled else {
            return Ok(Page::Consent { composition: scene.comp.0, prefix: self.prefix()? });
        };
        let markers = &scene.project.comp(scene.comp).ok_or("Missing composition.")?.markers;
        match &enabled.choices {
            Choices::Browse(indices) => {
                let &index = indices.get(cursor).ok_or("Choose an eligible marker.")?;
                Ok(Page::Browse { count: indices.len(), number: index + 1, marker: markers.get(index).ok_or("Missing marker.")? })
            }
            Choices::Preview(index) => Ok(Page::Preview { number: *index + 1, marker: markers.get(*index).ok_or("Missing marker.")? }),
        }
    }

    pub fn select(&mut self, session: &Session, cursor: usize) -> Result<(), String> {
        self.current(session)?;
        let Some(Enabled { choices, .. }) = &mut self.enabled else { return Err("Enable marker review first.".into()) };
        let Choices::Browse(indices) = choices else { return Err("Review again to switch markers.".into()) };
        *choices = Choices::Preview(*indices.get(cursor).ok_or("Choose an eligible marker.")?);
        Ok(())
    }

    pub fn confirm(self, session: &mut Session) -> Result<(), String> {
        let current = self.current(session)?;
        let Some(Enabled { grant, ticket, choices: Choices::Preview(index) }) = self.enabled else {
            return Err("Preview one marker before confirming removal.".into());
        };
        grant.finish(&session.plugin_review, &current, &ticket)?;
        let comp = current.scene.comp;
        let exact = (current, index);
        let consent = session.plugin_review.enable_tool(&self.offer, exact.clone())?;
        let ticket = consent.begin(&session.plugin_review, &exact)?;
        consent.finish(&session.plugin_review, &(session.inspection_target()?, index), &ticket)?;
        session
            .edit("Delete Marker", None, |project, _| {
                let markers = &mut project.comp_mut(comp).ok_or(EngineError::NoComp)?.markers;
                if index >= markers.len() {
                    return Err(EngineError::Other("Missing marker.".into()));
                }
                markers.remove(index);
                Ok(())
            })
            .map_err(|error| error.to_string())
    }
}

fn candidates(target: &Target, prefix: &str, ticket: &Ticket) -> Result<Vec<usize>, String> {
    let scene = &target.scene;
    let project = &scene.project;
    let comp = project.comp(scene.comp).ok_or("Missing composition.")?;
    if project.items.len() > MAX_ITEMS || comp.markers.len() > MAX_ITEMS {
        return Err("Marker review supports up to 4096 project items and 4096 composition markers.".into());
    }
    let mut layers = MAX_ITEMS;
    let mut nodes = 262_144;
    for (_, composition) in project.comps() {
        layers = layers.checked_sub(composition.layers.len()).ok_or("Marker review supports up to 4096 layers across the project.")?;
        for layer in &composition.layers {
            if layer.source.item() == Some(scene.comp) {
                return Err("Another layer uses this composition and can display its markers.".into());
            }
            check_group(&layer.props, &mut nodes, 0, ticket)?;
        }
    }
    let mut indices = Vec::new();
    for (index, m) in comp.markers.iter().enumerate() {
        if ticket.is_cancelled() {
            return Err("Marker removal cancelled.".into());
        }
        if !m.protected
            && m.duration == Tick::ZERO
            && m.time >= Tick::ZERO
            && m.time < comp.duration
            && m.url.is_empty()
            && m.frame_target.is_empty()
            && m.chapter.is_empty()
            && m.cue_point.is_none()
            && m.comment.len() <= 512
            && m.comment.starts_with(prefix)
        {
            indices.push(index);
        }
    }
    if indices.is_empty() {
        return Err("No eligible composition point markers match this prefix.".into());
    }
    Ok(indices)
}

fn check_group(group: &PropGroup, remaining: &mut usize, depth: usize, ticket: &Ticket) -> Result<(), String> {
    if depth > 64 || ticket.is_cancelled() || group.children.len() > *remaining {
        return Err("Dependency check cancelled or too large. No markers can be removed.".into());
    }
    *remaining -= group.children.len();
    for node in &group.children {
        match node {
            Node::Group(child) => check_group(child, remaining, depth + 1, ticket)?,
            Node::Prop(p) if p.expr.is_some() => return Err("Project expressions may depend on marker names, order or timing.".into()),
            Node::Prop(_) => {}
        }
    }
    Ok(())
}
