use super::{Frame, LayerTarget};
use effectcraft_project::{FootageKind, GroupKind, ItemId, ItemKind, LayerId, LayerSource, NO_LAYER, Node, Project, PropGroup, Value};
use std::collections::{BTreeMap, BTreeSet};

const MAX_BYTES: usize = 16 << 20;

pub(super) fn describe(t: &LayerTarget, depth: u8) -> Result<String, String> {
    if !(1..=16).contains(&depth) || t.project.items.len() > 4096 {
        return Err("Choose a depth of 1–16 and a project with at most 4096 items.".into());
    }
    let root = t.project.item(t.comp).ok_or("Missing composition.")?;
    if root.name.len() > 256 {
        return Err("Shorten the composition name to 256 bytes or fewer.".into());
    }
    Ok(format!(
        "Duplicate {:?} (#{}) and up to {depth} nested levels. Copy compositions and solids once, share footage and keep the original folders. Review the new names and links before applying.",
        root.name, t.comp.0
    ))
}

struct Plan<'a> {
    stopped: &'a dyn Fn() -> bool,
    remaining: usize,
    layers: usize,
    heights: BTreeMap<ItemId, Option<u8>>,
    order: Vec<ItemId>,
}

impl std::io::Write for Plan<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if (self.stopped)() {
            return Err(std::io::Error::other("Cancelled."));
        }
        self.remaining = self.remaining.checked_sub(bytes.len()).ok_or_else(|| std::io::Error::other("Dependencies exceed 16 MiB."))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Plan<'_> {
    fn visit(&mut self, project: &Project, id: ItemId, depth: u8) -> Result<u8, String> {
        if (self.stopped)() {
            return Err("Cancelled.".into());
        }
        if let Some(height) = self.heights.get(&id) {
            return height.ok_or("Composition cycle.".into());
        }
        let item = project.item(id).ok_or("Missing dependency.")?;
        if item.id != id || item.proxy.is_some() || item.name.len() > 256 || item.parent.is_some_and(|p| !project.item(p).is_some_and(|i| i.is_folder())) {
            return Err(format!("Check the ID, proxy, folder and name of item #{}.", id.0));
        }
        if self.heights.len() >= 128 {
            return Err("Choose at most 128 dependent items including the root.".into());
        }
        self.heights.insert(id, None);
        let mut height = 0;
        if let Some(comp) = item.as_comp() {
            self.layers += comp.layers.len();
            if self.layers > 512 || comp.essential.is_some() {
                return Err("Use at most 512 layers and remove Essential Graphics controls first.".into());
            }
            for layer in &comp.layers {
                if layer.flow.is_some() {
                    return Err("Remove baked motion before duplicating.".into());
                }
                let Some(child) = layer.source.item() else { continue };
                let source = project.item(child).ok_or("Missing layer source.")?;
                match (&layer.source, &source.kind) {
                    (LayerSource::Comp { .. }, ItemKind::Comp(_)) => {
                        let next = depth.checked_sub(1).ok_or("Nested composition exceeds the package depth.")?;
                        height = height.max(1 + self.visit(project, child, next)?);
                        if height > depth {
                            return Err("Nested composition exceeds the package depth.".into());
                        }
                    }
                    (LayerSource::Solid { .. }, ItemKind::Solid(_)) => {
                        self.visit(project, child, 0)?;
                    }
                    (LayerSource::Footage { .. }, ItemKind::Footage(f)) if !matches!(f.kind, FootageKind::Model | FootageKind::Data) => {
                        self.visit(project, child, 0)?;
                    }
                    _ => return Err("Unsupported or mismatched layer source.".into()),
                }
            }
        }
        serde_json::to_writer(&mut *self, item).map_err(|e| e.to_string())?;
        self.heights.insert(id, Some(height));
        self.order.push(id);
        Ok(height)
    }
}

fn remap_properties(group: &mut PropGroup, ids: &BTreeMap<LayerId, LayerId>, depth: usize) -> Result<(), String> {
    if depth > 32 || matches!(group.kind, GroupKind::Essential { .. }) || crate::roto::is_roto(group) || crate::roto::is_object_matte(group) {
        return Err("Deep property trees, Essential Properties and tracked mattes cannot be copied.".into());
    }
    if let Some(settings) = group.tracker_settings_mut()
        && let Some(target) = &mut settings.target
    {
        *target = *ids.get(target).ok_or("Missing tracker target.")?;
    }
    for node in &mut group.children {
        match node {
            Node::Group(g) => remap_properties(g, ids, depth + 1)?,
            Node::Prop(p) => {
                if p.expr.is_some() {
                    return Err("Remove expressions before copying. Their references may change.".into());
                }
                for v in std::iter::once(&mut p.value).chain(p.keys.iter_mut().map(|k| &mut k.value)) {
                    if let Value::Layer(Some(id)) = v
                        && *id != NO_LAYER
                    {
                        *id = ids.get(&LayerId(*id)).ok_or("Missing layer control target.")?.0;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn stage(t: &LayerTarget, depth: u8, stopped: &dyn Fn() -> bool) -> Result<(Project, Vec<Frame>, String), String> {
    describe(t, depth)?;
    let mut plan = Plan { stopped, remaining: MAX_BYTES, layers: 0, heights: BTreeMap::new(), order: vec![] };
    plan.visit(&t.project, t.comp, depth)?;
    let mut project = (*t.project).clone();
    project.fix_next_id();
    project.next_id.checked_add((MAX_BYTES - plan.remaining) as u64).ok_or("Project IDs exhausted.")?;
    let mut copies = BTreeMap::new();
    let mut summary = format!("{} layers · Each copy uses the first available numbered name. Footage stays linked.\n", plan.layers);
    for id in plan.order {
        if stopped() {
            return Err("Cancelled.".into());
        }
        let original = t.project.item(id).ok_or("Missing dependency.")?;
        if matches!(original.kind, ItemKind::Footage(_)) {
            summary.push_str(&format!("\nShare {} {:?} (#{})", original.type_name(), original.name, id.0));
            continue;
        }
        let mut copy = original.clone();
        copy.id = ItemId(project.alloc());
        copy.name = project.numbered_item_name(&original.name, |_| false);
        summary.push_str(&format!("\nCopy {} {:?} (#{}) → {:?} (#{})", original.type_name(), original.name, id.0, copy.name, copy.id.0));
        copies.insert(id, copy.id);
        if let ItemKind::Comp(comp) = &mut copy.kind {
            let mut ids = BTreeMap::new();
            let mut links = BTreeMap::new();
            for layer in &comp.layers {
                if layer.id.0 == NO_LAYER || ids.insert(layer.id, LayerId(project.alloc())).is_some() {
                    return Err("Invalid or duplicate layer ID.".into());
                }
                links.insert(layer.id, layer.referenced_layers().into_iter().filter(|id| id.0 != NO_LAYER).collect::<BTreeSet<_>>());
            }
            let mut done = BTreeSet::new();
            while !links.is_empty() {
                let before = links.len();
                links.retain(|id, deps| {
                    if deps.is_subset(&done) {
                        done.insert(*id);
                        false
                    } else {
                        true
                    }
                });
                if links.len() == before {
                    return Err("Missing or cyclic layer dependency.".into());
                }
            }
            for layer in &mut std::sync::Arc::make_mut(comp).layers {
                if stopped() {
                    return Err("Cancelled.".into());
                }
                let mapped = |id: LayerId| ids.get(&id).copied().ok_or("Missing layer.");
                let old = layer.id;
                layer.id = mapped(old)?;
                layer.parent = layer.parent.map(mapped).transpose()?;
                if let Some(matte) = &mut layer.track_matte {
                    matte.layer = mapped(matte.layer)?;
                }
                if let LayerSource::Comp { item } | LayerSource::Solid { item } = &mut layer.source {
                    *item = *copies.get(item).ok_or("Missing source copy.")?;
                }
                if let Some(item) = layer.source.item() {
                    summary.push_str(&format!("\n  Layer #{} → #{} uses item #{}", old.0, layer.id.0, item.0));
                }
                remap_properties(&mut layer.props, &ids, 0)?;
                let mut next = project.next_id - 1;
                layer.props.reassign_uids(&mut next);
                project.next_id = next + 1;
            }
        }
        project.items.insert(copy.id, copy);
    }
    Ok((project, vec![], summary))
}
