//! In-memory inventory only. Keep neither a package path nor a grant in a saved row.
use super::super::{Permission, Scene};
use super::{Plan, Record, Upgrade, fingerprint, same_shape, saved_schema};
use crate::Session;
use craft_plugin_review::{
    contract::SurfaceKind,
    library::{Catalog, Entry, Host, Route},
    recovery::{self, Recovery, Saved},
    tool::{self, Command, Tool},
};
use effectcraft_effects::{beacon, drift, optics, reviewed_filter, tile_motion};
use effectcraft_project::{ItemId, LayerId, LayerSource, Project, Renderer};
use std::sync::{Arc, Weak};

const MAX_LAYERS: usize = 1024;
const MAX_ROWS: usize = 32;
const MAX_CHILDREN: usize = 128;

pub struct Inventory {
    project: Weak<Project>,
    comp: ItemId,
    revision: u64,
    rows: Vec<Row>,
    pub partial: bool,
}

pub struct Row {
    pub layer: LayerId,
    pub name: String,
    pub kind: &'static str,
    pub identity: Option<String>,
    source: Source,
}

enum Source {
    Surface(Record),
    Fixed(&'static str),
}

pub enum State<'a> {
    Note(&'static str),
    Review(&'a Entry),
}

impl Record {
    // The catalog already inspected the package. Repainting the inventory must
    // neither open files nor replace a live review to discover a surface type.
    fn compatible(&self, entry: &Entry) -> bool {
        let d = &entry.descriptor;
        d.status.schema == tool::SCHEMA_ID
            && d.contract.saved_schema == Some((Host::EffectCraft, self.schema))
            && d.contract.surface_kind == Some(SurfaceKind::from(&self.settings))
            && matches!(entry.target(Host::EffectCraft), Ok(t) if t.route == Route::Tool)
    }
}

impl Inventory {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn upgrade<'a>(&self, index: usize, session: &Session, catalog: Option<&'a Catalog>) -> Option<&'a Entry> {
        let row = self.rows.get(index)?;
        let Source::Surface(record) = &row.source else { return None };
        let catalog = catalog?;
        if !self.current(session) || record.layer != row.layer.0 || session.state.selected_layers.as_slice() != [row.layer] || catalog.entries.len() > 1024 {
            return None;
        }
        let newest = catalog
            .entries
            .iter()
            .filter_map(|entry| {
                let s = &entry.descriptor.status;
                (s.id == record.id && s.version > record.version && record.compatible(entry)).then_some(s)
            })
            .max_by_key(|s| s.version)?;
        let hint = Saved { id: &record.id, version: Some(newest.version), digest: &newest.digest, schema: record.schema };
        let Recovery::Current(entry) = recovery::resolve(Some(hint), saved_schema(&record.settings), Host::EffectCraft, catalog) else { return None };
        Some(entry)
    }

    pub fn review_upgrade(&self, index: usize, session: &mut Session, catalog: Option<&Catalog>) -> Result<Scene, String> {
        let entry = self.upgrade(index, session, catalog).ok_or("Inspect again and select the original surface with a newer package.")?;
        let Source::Surface(record) = &self.rows[index].source else { return Err("Missing saved surface.".into()) };
        session.plugin_review_entry(entry)?;
        let offer = session.plugin_review.tool_offer(Host::EffectCraft)?;
        let Command::Surface(default) = &offer.tool.command else { return Err("Choose a surface tool.".into()) };
        if offer.status.id != record.id
            || offer.status.version != entry.descriptor.status.version
            || offer.status.digest != entry.descriptor.status.digest
            || !same_shape(&record.settings, default)
        {
            return Err("Upgrade requires a newer version of the same package and surface type.".into());
        }
        let target = session.scene_target()?;
        let plan = Plan {
            settings: record.settings.clone(),
            replace: true,
            upgrade: Some(Box::new(Upgrade { source: entry.clone(), saved: record.clone(), defaults: default.clone() })),
        };
        let description = plan.describe(&target)?;
        Ok(Scene { surface: Some(plan), offer, target, description, vertices: vec![], cue: None, transfer: None })
    }

    pub fn inspect(session: &Session) -> Option<Self> {
        let comp = session.active_comp_id()?;
        let c = session.project.comp(comp)?;
        let mut result =
            Self { project: Arc::downgrade(&session.project), comp, revision: session.revision, rows: Vec::new(), partial: c.layers.len() > MAX_LAYERS };
        for layer in c.layers.iter().take(MAX_LAYERS) {
            let mut push = |kind, source| {
                let identity = match &source {
                    Source::Surface(r) => {
                        let [a, b, c] = r.version;
                        Some(format!("{} · {a}.{b}.{c} · {}", r.id, r.digest))
                    }
                    _ => None,
                };
                result.rows.push(Row { layer: layer.id, name: layer.name.chars().take(80).collect(), kind, identity, source });
                result.rows.len() == MAX_ROWS
            };
            if let LayerSource::Mesh { geometry } = &layer.source
                && geometry.has_surface_recipe()
            {
                let source = match Record::read(geometry) {
                    Some(r) if supported(&r) => {
                        if r.comp != comp.0 || r.layer != layer.id.0 {
                            Source::Fixed("Native only · Select the original surface layer to regenerate.")
                        } else if fingerprint(geometry, &r.settings).ok() != Some(r.output) {
                            Source::Fixed("Changed geometry · Keep this mesh or create a separate surface.")
                        } else if c.layers.len() > MAX_LAYERS || c.layers.iter().filter(|l| l.id == layer.id).count() != 1 {
                            Source::Fixed("Ambiguous layer · Cannot verify a unique original in this composition.")
                        } else if layer.switches.locked {
                            Source::Fixed("Unlock this layer and inspect again.")
                        } else if c.renderer != Renderer::Advanced3D || c.pixel_aspect != 1.0 {
                            Source::Fixed("Use square pixels and Advanced 3D, then inspect again.")
                        } else {
                            Source::Surface(r)
                        }
                    }
                    _ => Source::Fixed("Unsupported surface record · Keep the native mesh. Try a compatible editor."),
                };
                if push("Surface", source) {
                    result.partial = true;
                    break;
                }
            }
            // Bound raw nodes, including non-group properties in imported projects.
            result.partial |= layer.props.children.len() > MAX_CHILDREN;
            let Some(effects) = layer.props.children.iter().take(MAX_CHILDREN).filter_map(|n| n.as_group()).find(|g| g.match_id == "effects") else { continue };
            result.partial |= effects.children.len() > MAX_CHILDREN;
            for effect in effects.children.iter().take(MAX_CHILDREN).filter_map(|n| n.as_group()) {
                let kind = match effect.match_id.as_str() {
                    optics::ID => "Optical Stack",
                    reviewed_filter::ID => "Reviewed Filter",
                    tile_motion::ID => "Looping Texture",
                    beacon::ID => "Beacon",
                    drift::ID => "Drift",
                    _ => continue,
                };
                const NATIVE_ONLY: &str = "Native only · Use Effect Controls. No package identity was saved.";
                let note = if effect.match_id == tile_motion::ID && effect.children.len() > MAX_CHILDREN {
                    result.partial = true;
                    "Texture settings not checked · Too many controls."
                } else if effect.match_id == tile_motion::ID {
                    // A static value cannot vouch for all frames. Inventory must
                    // never evaluate expressions or walk arbitrary key sequences.
                    match effect.get("motion") {
                        Some(p) if !p.keys.is_empty() || p.expr.as_ref().is_some_and(|e| e.enabled) => {
                            "Animated texture recipe not checked · Inspect individual frames in Effect Controls."
                        }
                        Some(p) if tile_motion::supports_recipe(&p.value) => NATIVE_ONLY,
                        _ => "Unsupported saved texture settings · Try a compatible editor.",
                    }
                } else {
                    NATIVE_ONLY
                };
                if push(kind, Source::Fixed(note)) {
                    result.partial = true;
                    return Some(result);
                }
            }
        }
        Some(result)
    }

    pub fn current(&self, session: &Session) -> bool {
        session.revision == self.revision && session.active_comp_id() == Some(self.comp) && self.project.ptr_eq(&Arc::downgrade(&session.project))
    }

    /// Consent is for the current original mesh and the reviewed file alone.
    pub fn enable(&self, index: usize, path: &std::path::Path, session: &Session, catalog: Option<&Catalog>, scene: &Scene) -> Result<Permission, String> {
        let changed = "Surface or package changed. Inspect again.";
        let entry = if scene.upgrades_surface() {
            let candidate = self.upgrade(index, session, catalog).ok_or(changed)?;
            let reviewed = scene.surface.as_ref().and_then(|plan| plan.upgrade.as_ref()).ok_or(changed)?;
            if reviewed.source.path != candidate.path || reviewed.saved.layer != scene.target.layer.0 {
                return Err(changed.into());
            }
            candidate
        } else {
            let State::Review(entry) = self.state(index, session, catalog) else { return Err(changed.into()) };
            entry
        };
        session.check_scene(scene, None)?;
        let status = &entry.descriptor.status;
        if !scene.regenerates_surface()
            || entry.path != path
            || scene.offer.status.id != status.id
            || scene.offer.status.version != status.version
            || scene.offer.status.digest != status.digest
        {
            return Err("Review the original surface package again.".into());
        }
        entry.read()?;
        session.enable_scene(scene)
    }

    /// Resolve against the full current snapshot, independently of search and favorites.
    pub fn state<'a>(&self, index: usize, session: &Session, catalog: Option<&'a Catalog>) -> State<'a> {
        let Some(row) = self.rows.get(index).filter(|_| self.current(session)) else {
            return State::Note("Composition changed. Inspect again to refresh saved results.");
        };
        let r = match &row.source {
            Source::Fixed(note) => return State::Note(note),
            Source::Surface(r) => r,
        };
        let Some(catalog) = catalog else { return State::Note("Choose a package folder below or wait for its scan to finish.") };
        let saved = Saved { id: &r.id, version: Some(r.version), digest: &r.digest, schema: r.schema };
        let entry = match recovery::resolve(Some(saved), saved_schema(&r.settings), Host::EffectCraft, catalog) {
            Recovery::Current(entry) => entry,
            Recovery::Missing => return State::Note("Missing package · Choose a folder containing the original file."),
            Recovery::Changed => return State::Note("Changed package · Restore the saved version and digest, then refresh."),
            Recovery::Conflict => return State::Note("Ambiguous package · Keep one original file in the folder and refresh."),
            Recovery::NativeOnly => return State::Note("Native only · Keep this mesh or create a separate surface."),
            Recovery::NewerState | Recovery::Unsupported => return State::Note("Unsupported · Try a compatible editor or package."),
        };
        if !r.compatible(entry) {
            return State::Note("Unsupported package · Use a compatible surface tool.");
        }
        if session.state.selected_layers.as_slice() != [row.layer] {
            return State::Note("Editable · Select just this layer to review the original package.");
        }
        State::Review(entry)
    }
}

fn supported(r: &Record) -> bool {
    // Use the SDK's identity and settings checks before displaying project-supplied text.
    r.schema == saved_schema(&r.settings)
        && r.digest.len() == 64
        && r.digest.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && (Tool {
            schema: tool::SCHEMA_ID.into(),
            id: r.id.clone(),
            version: r.version,
            title: "Surface".into(),
            command: Command::Surface(r.settings.clone()),
        })
        .validate()
        .is_ok()
}
