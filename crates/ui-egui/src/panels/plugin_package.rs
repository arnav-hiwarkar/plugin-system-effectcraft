//! Effect ▸ Plugin Package… and the Plugin Workspace library share the same review.
//!
//! 1. **Choose**: pick a `.craftplugin` file in the native chooser, or import the Beacon package
//!    bundled with this build. Both are explicit imports through the shared plugin kit; each one
//!    replaces the previous review and makes any earlier grant stale.
//! 2. **Review**: the package's id, version, digest and the permission it asks for, switched off.
//!    Nothing runs yet.
//! 3. **Enable**: only this click asks the kit for a grant, for the one selected layer as it is now
//!    (project state, composition, selection). A Motion is granted for the whole layer selection
//!    in its order instead; a text-only Motion can instead animate the characters or words of one
//!    text layer, chosen before Enable and bound to the grant. A Formation can also be placed in
//!    front of the active camera: that choice comes before Enable and binds the camera and its
//!    frame too.
//! 4. **Preview**: native controls start from the package's settings; the frame is rendered from a
//!    private copy of the project. One render runs at a time: a change of controls or frame
//!    stops the render it makes obsolete, its result is never shown, and only the newest controls
//!    render next. An edit, undo, redo, selection change or re-import makes the grant stale:
//!    Apply is then refused and the workspace says why.
//! 5. **Apply** adds a native effect, Formation layers or Motion keys in one undo step (saved
//!    with the project like any edit) and spends the grant. **Cancel** drops the grant and
//!    leaves the project as it was.
//!
//! Automation ids: `dialog.pluginPackage.choose`, `dialog.pluginPackage.bundled`,
//! `dialog.pluginPackage.enable`, `dialog.pluginPackage.reset`, `dialog.pluginPackage.apply`,
//! `dialog.pluginPackage.cancel`, `dialog.pluginPackage.placeCamera`,
//! `dialog.pluginPackage.cameraDistance`, `dialog.pluginPackage.cameraFollow`,
//! `dialog.pluginPackage.group`, `dialog.pluginPackage.preview`, `dialog.pluginPackage.compare`,
//! `dialog.pluginPackage.lightHandle`, `dialog.pluginPackage.point<N>`, `dialog.pluginPackage.inspectFrame`,
//! `dialog.pluginPackage.frame`, `dialog.pluginPackage.form`, `dialog.pluginPackage.ringTube`,
//! `dialog.pluginPackage.stretchX`, `dialog.pluginPackage.stretchY`, `dialog.pluginPackage.stretchZ`,
//! `dialog.pluginPackage.variation`, `dialog.pluginPackage.variationSeed`, `dialog.pluginPackage.links`,
//! `dialog.pluginPackage.linkWidth`, `dialog.pluginPackage.smoothness`, `dialog.pluginPackage.particles`, `dialog.pluginPackage.fitParticles`,
//! `dialog.pluginPackage.units<N>`, `dialog.pluginPackage.keySpacing`, `dialog.pluginPackage.keyEase`.

mod card;
mod cleanup;
mod inspection;
mod paint;
mod scene;
mod track;
mod view;
use effectcraft_engine::commands::plugin_review::{
    CameraLook, DRIFT_LIMIT, Form, KEY_BUDGET, KeyEase, KeySpacing, LayerFrame, LayerGrant, LayerLook, Links, MOTION_KEYS, MOTION_LIMIT, MotionUnits, Offer,
    PreviewTask, Settings, SolidLook, Status, drift_capacity,
    library::{self, Host, Route},
    library_panel, motion_refusal,
};
#[cfg(not(target_arch = "wasm32"))]
use effectcraft_engine::commands::plugin_review::{PresetFiles, PresetPicker, preset_files};
use effectcraft_engine::project::LayerId;
use egui::{Color32, vec2};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::dock::WorkspaceExt;
use crate::i18n::tr;
use crate::theme::Tokens;
use crate::{Dialog, DialogAnswer, EffectcraftApp, FileDialog};

/// The command id a native chooser's answer comes back under.
pub(crate) const CHOOSE: &str = "plugin.package.choose";

/// The long side of the preview, in pixels.
const PREVIEW_SIDE: u32 = 360;

/// The review dialog or its enabled workspace.
pub(crate) enum Flow {
    Cleanup(Box<cleanup::Dialog>),
    Inspection(Box<inspection::Dialog>),
    Scene(Box<scene::Dialog>),
    Track(Box<track::Dialog>),
    Card(Box<card::Dialog>),
    /// Nothing reviewed, or the last import failed (`error`).
    Choose {
        error: Option<String>,
    },
    Picking(u64, Picker),
    /// A package reviewed and offered as a layer effect, switched off. `camera`: the user
    /// chose to let a Formation read the active camera when they enable it.
    Offered {
        offer: Offer,
        error: Option<String>,
        camera: bool,
    },
    /// Enabled for one layer.
    Enabled(Box<Enabled>),
    Stale(String),
}

pub(crate) enum Picker {
    Package,
    #[cfg(not(target_arch = "wasm32"))]
    Preset(Box<Enabled>, PresetPicker),
    Mesh(Box<Flow>),
    Art(Box<scene::Dialog>, bool),
    Track(Box<track::Dialog>, bool),
    Picture(Box<scene::Dialog>),
    Cue(Box<scene::Dialog>, effectcraft_engine::commands::plugin_review::scene::CueKind),
    Folder,
}

/// A held grant with its controls and preview.
pub(crate) struct Enabled {
    /// Keep widget state with this grant as its panel moves between docks and layouts.
    scope: egui::Id,
    offer: Offer,
    grant: LayerGrant,
    /// The layer the grant is for.
    layer: LayerId,
    look: LayerLook,
    /// The complete draft submitted for the current package frame, independent of Compare.
    submitted: Option<LayerLook>,
    #[cfg(not(target_arch = "wasm32"))]
    preset_files: PresetFiles,
    paint: Option<paint::Paint>,
    preview: Option<view::Shown>,
    pending: Option<Job>,
    stage: view::Stage,
    /// The controls changed since the last preview.
    dirty: bool,
    error: Option<String>,
}

impl Enabled {
    fn current_frame(&self) -> bool {
        !self.dirty
            && self.error.is_none()
            && self.submitted.as_ref() == Some(&self.look)
            && self.pending.as_ref().is_none_or(|job| job.original)
            && self.preview.as_ref().is_some_and(|shown| self.stage.frame_key(shown.key) == self.stage.frame_key(self.look.preview_frame))
    }

    fn ready(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.preset_files.pending() {
            return false;
        }
        self.current_frame() && self.pending.is_none() && self.paint.as_ref().is_none_or(paint::Paint::ready)
    }

    /// Run both before polling and immediately after editing. A hidden tab or a picker
    /// may delay the next repaint indefinitely. Do not leave obsolete work running.
    fn reconcile(&mut self) {
        self.dirty |= self.submitted.as_ref() != Some(&self.look);
        if self.pending.as_ref().is_some_and(|job| !job.superseded && job.obsolete(self))
            && let Some(job) = &mut self.pending
        {
            job.superseded = true;
            job.task.interrupt();
        }
    }
}

/// The one private render in flight: the package frame, or the original frame for Compare.
/// Dropping it stops the render.
struct Job {
    task: PreviewTask<Shot>,
    // A superseded result is silent. A deadline must still reach the artist.
    superseded: bool,
    /// The [`LayerLook::preview_frame`] it renders.
    key: Option<u32>,
    original: bool,
}

/// A finished frame in texture pixels, made on the render worker so the dialog only uploads it.
struct Shot {
    pixels: egui::ColorImage,
    frame: LayerFrame,
}

impl Shot {
    /// The frame over the composition background. Every pixel is opaque, so its colour is
    /// already premultiplied.
    fn of(mut frame: LayerFrame, background: [f32; 3]) -> Self {
        let size = [frame.image.width as usize, frame.image.height as usize];
        let pixels = egui::ColorImage::from_rgba_premultiplied(size, &frame.image.to_rgba8_over(background));
        frame.image = Default::default();
        Shot { pixels, frame }
    }
}

impl Job {
    /// Start `work` and turn its frame into texture pixels over `background` on the same
    /// worker. A stopped render skips the conversion: its result is never shown.
    fn start(
        work: impl FnOnce(Arc<AtomicBool>) -> Result<LayerFrame, String> + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
        key: Option<u32>,
        reviewed_digest: Option<&str>,
        background: [f32; 3],
    ) -> Result<Self, String> {
        let render = move |worker: Arc<AtomicBool>| {
            let frame = work(worker.clone())?;
            if worker.load(Ordering::Acquire) {
                return Err("Preview cancelled.".into());
            }
            Ok(Shot::of(frame, background))
        };
        let task = match reviewed_digest {
            Some(digest) => PreviewTask::start_reviewed(digest, render, wake),
            // Compare renders the unmodified project without running the package.
            None => PreviewTask::start_interruptible(render, wake),
        }?;
        Ok(Job { task, superseded: false, key, original: reviewed_digest.is_none() })
    }

    /// Whether the dialog no longer wants this frame: the controls changed after a package
    /// frame started, or another frame is inspected.
    fn obsolete(&self, on: &Enabled) -> bool {
        on.stage.frame_key(self.key) != on.stage.frame_key(on.look.preview_frame) || if self.original { on.stage.tool != view::Tool::Compare } else { on.dirty }
    }
}

/// Open the dialog: on the package already under review, or on Choose.
pub(crate) fn open(app: &mut EffectcraftApp) {
    sync_project(app);
    check_selection(app);
    if matches!(app.plugin_package, Some(Flow::Enabled(_))) && app.ui.dock.is_open(WORKSPACE) {
        app.show_panel(WORKSPACE);
        return;
    }
    review(app);
}

fn review(app: &mut EffectcraftApp) {
    let flow = match app.session.plugin_review_status() {
        Some(_) => offered(app),
        None => Flow::Choose { error: None },
    };
    app.plugin_package = Some(flow);
    app.dialog = Some(Dialog::PluginPackage);
}

/// The offer for the package under review, or why it can't be enabled for the layer.
fn offered(app: &EffectcraftApp) -> Flow {
    if let Ok(offer) = app.session.plugin_review.tool_offer(Host::EffectCraft) {
        let tool = offer.tool;
        let [a, b, c] = tool.version;
        let title = format!("{} · {} · {a}.{b}.{c}\n{}\n{} · {}", tool.title, tool.id, offer.status.digest, tool.command.name(), tool.command.permission());
        if app.session.inspection_package() {
            return Flow::Inspection(Box::new(inspection::Dialog::new(title, app.session.inspection_offer())));
        }
        if app.session.cleanup_package() {
            return Flow::Cleanup(Box::new(cleanup::Dialog::new(title, app.session.cleanup_offer())));
        }
        if app.session.tracking_package() {
            return Flow::Track(Box::new(track::Dialog::new(title, app.session.tracking_offer(), app.session.position_tracking_offer())));
        }
        return Flow::Scene(Box::new(scene::Dialog::new(title, app.session.scene_offer())));
    }
    if let Ok(offer) = app.session.plugin_review.card_offer() {
        return Flow::Card(Box::new(card::Dialog::new(offer, app.session.card_instance())));
    }
    match app.session.plugin_layer_offer() {
        Ok(offer) => Flow::Offered { offer, error: None, camera: false },
        Err(e) => Flow::Choose { error: Some(e) },
    }
}

/// After an import (picked or bundled): show its offer, or the failure. Any grant held before is
/// dropped with the old flow.
fn imported(app: &mut EffectcraftApp, result: Result<Status, String>) {
    let flow = match result {
        Ok(_) => offered(app),
        Err(e) => Flow::Choose { error: Some(format!("{}: {e}", tr("The package was not imported"))) },
    };
    app.plugin_package = Some(flow);
}

fn choose(app: &mut EffectcraftApp, picker: Picker) {
    use std::sync::atomic::AtomicU64;
    static PICK: AtomicU64 = AtomicU64::new(1);
    let serial = PICK.fetch_add(1, Ordering::Relaxed);
    let save = match &picker {
        #[cfg(not(target_arch = "wasm32"))]
        Picker::Preset(_, request) if request.saving() => Some(("preset.json", "json")),
        Picker::Track(_, true) => Some(("Track.json", "json")),
        Picker::Picture(_) => Some(("ProofFrame.qoi", "qoi")),
        Picker::Art(_, true) => Some(("Outlines.json", "json")),
        _ => None,
    };
    let art = matches!(&picker, Picker::Art(..));
    let extension = match &picker {
        Picker::Package => {
            app.session.plugin_review_clear();
            Some("craftplugin")
        }
        Picker::Mesh(_) => Some("obj"),
        Picker::Picture(_) => Some("qoi"),
        Picker::Cue(_, kind) => Some(kind.extension()),
        #[cfg(not(target_arch = "wasm32"))]
        Picker::Preset(..) => Some("json"),
        Picker::Art(..) | Picker::Track(..) => Some("json"),
        Picker::Folder => None,
    };
    app.dialog = Some(Dialog::PluginPackage);
    app.plugin_package = Some(Flow::Picking(serial, picker));
    if let Some(spawn) = app.hooks.file_dialog_async.as_ref() {
        let tx = app.dialog_answers.0.clone();
        app.file_dialogs.opened();
        spawn(
            if let Some((default, ext)) = save {
                FileDialog::Save { default: default.into(), ext: ext.into(), project: false }
            } else if art {
                FileDialog::Open { exts: vec!["json".into(), "craftart".into()], many: false }
            } else {
                extension.map_or(FileDialog::Folder, |ext| FileDialog::Open { exts: vec![ext.into()], many: false })
            },
            Box::new(move |paths| {
                let _ = tx.send(DialogAnswer { project_epoch: None, command: CHOOSE.into(), key: "path", params: serde_json::Value::from(serial), paths });
            }),
        );
        return;
    }
    let paths = match (save, extension) {
        (Some((default, _)), _) => app.hooks.save_dialog(default).map(|path| path.into_iter().collect()),
        _ if art => app.hooks.pick_files.as_ref().map(|pick| pick(&["json", "craftart"])),
        (_, Some(ext)) => app.hooks.pick_files.as_ref().map(|pick| pick(&[ext])),
        (_, None) => app.hooks.pick_folder.as_ref().map(|pick| pick().into_iter().collect()),
    };
    answered(app, Some(serial), paths.ok_or_else(|| tr("No file chooser is available here.").to_string()));
}

pub(crate) fn answered(app: &mut EffectcraftApp, serial: Option<u64>, paths: Result<Vec<String>, String>) {
    sync_project(app);
    let paused = app.dialog == Some(Dialog::UnsavedChanges) && app.dialog_state.unsaved.resume_plugin;
    if paused {
        app.dialog = Some(Dialog::PluginPackage);
    }
    accept_picker(app, serial, paths);
    if paused {
        app.dialog_state.unsaved.resume_plugin = app.dialog == Some(Dialog::PluginPackage);
        app.dialog = Some(Dialog::UnsavedChanges);
    }
}

fn accept_picker(app: &mut EffectcraftApp, serial: Option<u64>, paths: Result<Vec<String>, String>) {
    if app.dialog != Some(Dialog::PluginPackage) || !matches!(&app.plugin_package, Some(Flow::Picking(current, _)) if Some(*current) == serial) {
        return;
    }
    let Some(Flow::Picking(_, picker)) = app.plugin_package.take() else { return };
    #[cfg(not(target_arch = "wasm32"))]
    if let Picker::Preset(mut on, request) = picker {
        app.dialog = None;
        if !app.ui.dock.is_open(WORKSPACE) {
            return;
        }
        if let Err(error) = app.session.plugin_layer_check(&on.grant) {
            app.plugin_package = Some(Flow::Stale(error));
            return;
        }
        if request.live() {
            if blocked(app) {
                on.preset_files.reset();
            } else {
                let selected = paths.and_then(|paths| match paths.as_slice() {
                    [] => {
                        on.preset_files.reset();
                        Ok(())
                    }
                    [path] if !path.is_empty() => on.preset_files.selected(request, std::path::Path::new(path)),
                    _ => Err(tr("Choose one preset file.").to_string()),
                });
                if let Err(error) = selected {
                    on.preset_files.reset();
                    on.preset_files.report(error);
                }
            }
        }
        app.plugin_package = Some(Flow::Enabled(on));
        return;
    }
    if matches!(picker, Picker::Folder) {
        app.dialog = None;
        if blocked(app) || !app.ui.dock.is_open(WORKSPACE) {
            return;
        }
        let result = paths.and_then(|paths| match paths.as_slice() {
            [] => Ok(()),
            [path] if !path.is_empty() => app.plugin_library.start(path.into()),
            _ => Err(tr("Choose one folder.").to_string()),
        });
        if let Err(error) = result {
            app.plugin_package = Some(Flow::Choose { error: Some(error) });
            app.dialog = Some(Dialog::PluginPackage);
        }
        return;
    }
    if let Picker::Track(mut dialog, export) = picker {
        if blocked(app) {
            app.dialog = None;
            return;
        }
        dialog.picked(app, export, paths);
        app.plugin_package = Some(Flow::Track(dialog));
        return;
    }
    if let Picker::Picture(mut dialog) = picker {
        if blocked(app) {
            app.dialog = None;
            return;
        }
        dialog.picked_picture(app, paths);
        app.plugin_package = Some(Flow::Scene(dialog));
        return;
    }
    if let Picker::Cue(mut dialog, _) = picker {
        if blocked(app) {
            app.dialog = None;
            return;
        }
        dialog.picked_cue(app, paths);
        app.plugin_package = Some(Flow::Scene(dialog));
        return;
    }
    if let Picker::Art(mut dialog, export) = picker {
        if blocked(app) {
            app.dialog = None;
            return;
        }
        dialog.picked(app, export, paths);
        app.plugin_package = Some(Flow::Scene(dialog));
        return;
    }
    if let Picker::Mesh(previous) = picker {
        app.plugin_package = Some(*previous);
        if let Some(Flow::Offered { offer, error, .. }) = &mut app.plugin_package {
            match paths {
                Ok(paths) if paths.is_empty() => {}
                Ok(paths) if paths.len() == 1 => *error = offer.choose_mesh_file(std::path::Path::new(&paths[0])).err(),
                Ok(_) => *error = Some(tr("Choose one OBJ file.").to_string()),
                Err(reason) => *error = Some(reason),
            }
        }
        return;
    }
    app.plugin_package = Some(Flow::Choose { error: None });
    match paths {
        Err(e) => app.plugin_package = Some(Flow::Choose { error: Some(e) }),
        Ok(paths) if paths.is_empty() => {}
        Ok(paths) if paths.len() == 1 => {
            let result = app.session.plugin_review_import_file(std::path::Path::new(&paths[0]));
            imported(app, result);
        }
        Ok(_) => app.plugin_package = Some(Flow::Choose { error: Some(tr("Choose one package.").to_string()) }),
    }
}

/// What the user asked for this frame.
enum Act {
    Choose,
    #[cfg(not(target_arch = "wasm32"))]
    ChoosePreset(PresetPicker),
    #[cfg(not(target_arch = "wasm32"))]
    RetryPreset,
    ChooseMesh,
    ChooseArt(bool),
    ChooseTrack(bool),
    SaveTrack,
    ChoosePicture,
    ChooseCue(effectcraft_engine::commands::plugin_review::scene::CueKind),
    Browse,
    Bundled,
    Grade,
    Formation,
    Drift,
    Enable,
    ReviewAgain,
    ConfirmRemoval,
    Reset,
    Apply,
    Cancel,
}

const WORKSPACE: crate::dock::PanelKind = crate::dock::PanelKind::PluginWorkspace;

fn blocked(app: &EffectcraftApp) -> bool {
    app.synthetic_in_flight || app.agent_in_flight || app.session.command_gate.is_some()
}

// A screenshot settles over multiple frames after the command gate is restored.
// Hide both views until the last callback or timeout, without treating a local
// picker's reply as synthetic input or cancelling the artist's review.
fn hide_review(app: &EffectcraftApp) -> bool {
    blocked(app) || !app.pending_screenshots.is_empty()
}

fn check_selection(app: &mut EffectcraftApp) {
    if let Some(Flow::Enabled(on)) = &app.plugin_package
        && let Err(error) = app.session.plugin_layer_check(&on.grant)
    {
        app.plugin_package = Some(Flow::Stale(error));
    }
}

fn discard_project_ui(app: &mut EffectcraftApp) {
    // Drop the receivers, textures and grants together, including nested picker state.
    // PreviewTask signals interruption without joining its worker.
    app.plugin_package = None;
    app.plugin_library.clear();
    app.saved_plugins = None;
    app.dialog_state.unsaved.resume_plugin = false;
    if app.dialog == Some(Dialog::PluginPackage) {
        app.dialog = None;
    }
}

impl EffectcraftApp {
    /// Retire plugin work on host exit without waiting for preview threads.
    pub fn shutdown_plugins(&mut self) {
        self.session.plugin_review_clear();
        discard_project_ui(self);
    }
}

pub(crate) fn sync_project(app: &mut EffectcraftApp) {
    let epoch = app.session.script_ui.project_epoch;
    if app.plugin_project_epoch != epoch {
        app.plugin_project_epoch = epoch;
        // A command may already have imported a new package since replacement.
        discard_project_ui(app);
    }
}

pub(crate) fn sync(app: &mut EffectcraftApp) {
    sync_project(app);
    let workspace_picker = matches!(app.plugin_package, Some(Flow::Picking(_, Picker::Folder)));
    #[cfg(not(target_arch = "wasm32"))]
    let workspace_picker = workspace_picker || matches!(app.plugin_package, Some(Flow::Picking(_, Picker::Preset(..))));
    if workspace_picker && !app.ui.dock.is_open(WORKSPACE) {
        app.plugin_package = None;
        // Keep the save prompt open, but never resume a chooser whose workspace closed.
        app.dialog_state.unsaved.resume_plugin = false;
        if app.dialog == Some(Dialog::PluginPackage) {
            app.dialog = None;
        }
        return;
    }
    if app.dialog == Some(Dialog::UnsavedChanges) && app.dialog_state.unsaved.resume_plugin {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    if app.dialog == Some(Dialog::PluginPackage)
        && let Some(Flow::Picking(_, Picker::Preset(on, _))) = &app.plugin_package
        && let Err(error) = app.session.plugin_layer_check(&on.grant)
    {
        app.plugin_package = Some(Flow::Stale(error));
        app.dialog = None;
        return;
    }
    if matches!(app.plugin_package, Some(Flow::Enabled(_) | Flow::Stale(_))) {
        if !app.ui.dock.is_open(WORKSPACE) {
            app.plugin_package = None;
        } else if !crate::menus::panel_shown(app, WORKSPACE) {
            check_selection(app);
        }
    } else if app.dialog != Some(Dialog::PluginPackage) {
        app.plugin_package = None;
    }
}

fn library_action(app: &mut EffectcraftApp, action: library::Action) {
    if blocked(app) || app.dialog.is_some() {
        return;
    }
    match action {
        library::Action::ChooseFolder => choose(app, Picker::Folder),
        library::Action::Review(entry) => {
            app.plugin_package = None;
            let result = app.session.plugin_review_entry(&entry);
            imported(app, result);
            app.dialog = Some(Dialog::PluginPackage);
        }
    }
}

enum SavedAction {
    Original(Box<library::Entry>),
    Upgrade(std::path::PathBuf),
}

fn saved_results(app: &mut EffectcraftApp, ui: &mut egui::Ui) -> Option<(usize, SavedAction)> {
    use effectcraft_engine::commands::plugin_review::scene::saved::{Inventory, State};
    let inspect = ui.button(tr("Inspect Saved Results"));
    app.auto.add("pluginWorkspace.inspect", inspect.rect, "Inspect Saved Results");
    if inspect.clicked() {
        app.saved_plugins = Inventory::inspect(&app.session);
    }
    if app.session.active_comp_id().is_none() {
        ui.label(tr("Open a composition to inspect saved results."));
        return None;
    }
    let inventory = app.saved_plugins.as_ref()?;
    if !inventory.current(&app.session) {
        ui.label(tr("Composition changed. Inspect again to refresh saved results."));
        return None;
    }
    if inventory.partial {
        ui.label(tr("Inspection limit reached. Some layers or effects may be omitted."));
    } else if inventory.rows().is_empty() {
        ui.label(tr("No surface records or recognized native effects in this composition."));
    }
    for (index, row) in inventory.rows().iter().enumerate() {
        ui.strong(format!("{} · #{} · {}", tr(row.kind), row.layer.0, row.name));
        if let Some(identity) = &row.identity {
            ui.add(egui::Label::new(identity.as_str()).wrap());
        }
        match inventory.state(index, &app.session, app.plugin_library.report()) {
            State::Note(note) => {
                ui.label(tr(note));
            }
            State::Review(entry) => {
                let label = format!("{} #{}", tr("Review Surface on Layer"), row.layer.0);
                let button = ui
                    .push_id((app.plugin_project_epoch, app.session.revision, row.layer.0, &entry.path, &entry.descriptor.status.digest), |ui| {
                        ui.button(label.as_str())
                    })
                    .inner;
                app.auto.add(&format!("pluginWorkspace.surface.{index}"), button.rect, &label);
                if button.clicked() {
                    return Some((index, SavedAction::Original(Box::new(entry.clone()))));
                }
            }
        }
        if let Some(entry) = inventory.upgrade(index, &app.session, app.plugin_library.report()) {
            let status = &entry.descriptor.status;
            let [a, b, c] = status.version;
            let label = format!("{} #{} · {a}.{b}.{c}", tr("Review Surface Upgrade on Layer"), row.layer.0);
            let button =
                ui.push_id((app.plugin_project_epoch, app.session.revision, row.layer.0, &entry.path, &status.digest), |ui| ui.button(label.as_str())).inner;
            app.auto.add(&format!("pluginWorkspace.upgrade.{index}"), button.rect, &label);
            if button.clicked() {
                return Some((index, SavedAction::Upgrade(entry.path.clone())));
            }
        }
    }
    None
}

pub(crate) fn panel(app: &mut EffectcraftApp, ui: &mut egui::Ui, rect: egui::Rect) {
    sync_project(app);
    check_selection(app);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(8.0)).layout(egui::Layout::top_down(egui::Align::Min)));
    // A disabled panel still renders textures, polls workers and reads keyboard state.
    if hide_review(app) {
        ui.label(tr("The plugin workspace is private during automation."));
        return;
    }
    let disabled = app.dialog.is_some();
    if disabled {
        ui.disable();
    }
    if let Some(Flow::Stale(error)) = &app.plugin_package {
        ui.colored_label(app.tokens.danger, error.as_str());
        let review = ui.button(tr("Review Again"));
        app.auto.add("dialog.pluginPackage.enable", review.rect, "Review Again");
        let cancel = ui.button(tr("Cancel"));
        app.auto.add("dialog.pluginPackage.cancel", cancel.rect, "Cancel");
        if !disabled && review.clicked() {
            open(app);
        } else if !disabled && cancel.clicked() {
            app.plugin_package = None;
        }
        return;
    }
    if !matches!(app.plugin_package, Some(Flow::Enabled(_))) {
        egui::ScrollArea::vertical().id_salt("plugin_library").show(&mut ui, |ui| {
            let status = app.session.plugin_review_status();
            if let Some(status) = &status {
                let [major, minor, patch] = status.version;
                ui.strong(format!("{} · {major}.{minor}.{patch} · {}", status.id, tr("Off")));
            }
            ui.label(tr("Select layers or keys, then review a package to start a private preview."));
            let r = ui.button(tr("Review Plugin Package..."));
            app.auto.add("pluginWorkspace.review", r.rect, "Review Plugin Package");
            if r.clicked() && !disabled {
                open(app);
            }
            if status.is_some() {
                let clear = ui.button(tr("Clear Plugin Review"));
                app.auto.add("pluginWorkspace.clear", clear.rect, "Clear Plugin Review");
                if clear.clicked()
                    && !disabled
                    && let Err(error) = crate::menus::invoke(app, ui.ctx(), "plugin.review.clear", serde_json::json!({}))
                {
                    app.plugin_package = Some(Flow::Choose { error: Some(error) });
                    app.dialog = Some(Dialog::PluginPackage);
                }
            }
            ui.separator();
            if !disabled && app.dialog.is_none() {
                if let Some((index, action)) = saved_results(app, ui) {
                    let path = match action {
                        SavedAction::Original(entry) => {
                            let path = entry.path.clone();
                            library_action(app, library::Action::Review(entry));
                            path
                        }
                        SavedAction::Upgrade(path) => {
                            let Some(inventory) = &app.saved_plugins else { return };
                            let proposal = inventory.review_upgrade(index, &mut app.session, app.plugin_library.report());
                            app.plugin_package = Some(Flow::Scene(Box::new(scene::Dialog::new(tr("Review Surface Upgrade").to_string(), proposal))));
                            app.dialog = Some(Dialog::PluginPackage);
                            path
                        }
                    };
                    if let Some(Flow::Scene(dialog)) = &mut app.plugin_package {
                        dialog.saved_row = Some((index, path));
                    }
                    return;
                }
                ui.separator();
                if let Some(action) = library_panel!(ui, &mut app.plugin_library, Host::EffectCraft, &[Route::Layer, Route::Card, Route::Tool], |rect| {
                    app.auto.add("pluginWorkspace.chooseFolder", rect, "Choose folder");
                }) {
                    library_action(app, action);
                }
            }
        });
        return;
    }
    let Some(Flow::Enabled(mut on)) = app.plugin_package.take() else { return };
    let ctx = ui.ctx().clone();
    let t = app.tokens;
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        let ready = on.ready();
        let mut button = |id: &str, label: &str, enabled: bool, action: Act| {
            let r = ui.add_enabled(enabled, egui::Button::new(tr(label)));
            app.auto.add(&format!("dialog.pluginPackage.{id}"), r.rect, label);
            if r.clicked() {
                act = Some(action);
            }
        };
        button("apply", "Apply", ready, Act::Apply);
        button("reset", "Reset Controls", true, Act::Reset);
        button("cancel", "Cancel", true, Act::Cancel);
        button("review", "Review Again", true, Act::ReviewAgain);
    });
    if !disabled && matches!(act, Some(Act::Cancel | Act::ReviewAgain | Act::Reset)) {
        app.plugin_package = Some(Flow::Enabled(on));
        dispatch(app, act);
        ctx.request_repaint();
        return;
    }
    if act.is_none() {
        refresh(app, &ctx, &mut on);
    }
    ui.separator();
    let id = on.scope;
    ui.spacing_mut().slider_width = (ui.available_width() * 0.34).clamp(65.0, 140.0);
    if ui.available_width() >= 700.0 {
        ui.columns(2, |columns| {
            let [left, right] = columns else { return };
            egui::ScrollArea::vertical().id_salt((id, "preview")).show(left, |ui| preview(app, ui, &t, &mut on));
            egui::ScrollArea::vertical().id_salt((id, "settings")).show(right, |ui| settings(app, ui, &t, &mut on, &mut act));
        });
    } else {
        egui::ScrollArea::both().id_salt((id, "stack")).show(&mut ui, |ui| {
            preview(app, ui, &t, &mut on);
            settings(app, ui, &t, &mut on, &mut act);
        });
    }
    on.reconcile();
    if on.dirty && on.pending.is_none() {
        ctx.request_repaint();
    }
    if matches!(act, Some(Act::Apply)) && !on.ready() {
        act = None;
    }
    app.plugin_package = Some(Flow::Enabled(on));
    if !disabled {
        dispatch(app, act);
    }
}

fn preview(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, on: &mut Enabled) {
    ui.scope_builder(egui::UiBuilder::new().scope_id(on.scope.with("preview")), |ui| preview_body(app, ui, t, on));
}

fn preview_body(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, on: &mut Enabled) {
    let ctx = ui.ctx().clone();
    let mut layer = app.session.active_comp().and_then(|c| c.layer(on.layer)).map(|l| l.name.clone()).unwrap_or_default();
    if let more @ 1.. = on.offer.selected_layers().len().saturating_sub(1) {
        layer = format!("{layer} + {more} {}", tr("more, in selection order"));
    }
    ui.strong(format!("{} · {layer}", on.offer.status.id));
    if let Some(error) = &on.error {
        ui.colored_label(t.danger, error.as_str());
    }
    if on.pending.is_some() || on.dirty {
        ui.spinner();
        ui.label(tr("Rendering private preview…"));
    }
    ui.add_space(8.0);
    if on.preview.is_some() || on.error.is_none() {
        on.stage.tools(ui, app, &on.look, &on.offer.controls, t);
    }
    if on.offer.required.optics && LayerLook::GPU_COMPARISON {
        if ui.checkbox(&mut on.look.compare_gpu, tr("Compare GPU with CPU on this preview")).changed() {
            on.dirty = true;
            ctx.request_repaint();
        }
        if on.look.compare_gpu
            && on.current_frame()
            && let Some(report) = on.preview.as_ref().and_then(|p| p.gpu_report.as_deref())
        {
            ui.weak(report);
        }
    }
    if let Some(shown) = &on.preview {
        let live = on.current_frame();
        if !shown.report.is_empty() && live {
            egui::ScrollArea::vertical().id_salt("timing_change_list").max_height(128.0).show(ui, |ui| {
                for row in &shown.report {
                    ui.label(row);
                }
            });
        }
        let canvas = ui.scope_builder(egui::UiBuilder::new().scope_id(on.scope.with("canvas")), |ui| on.stage.canvas(ui, app, &mut on.look, shown, live, t));
        if canvas.inner {
            on.dirty = true;
            ctx.request_repaint();
        }
    }
    if let Some(note) = &on.stage.note {
        ui.label(egui::RichText::new(note.as_str()).color(t.text_dim));
    }
    ui.add_space(8.0);
    if on.stage.frames(ui, app, &mut on.look, t) {
        on.dirty = true;
        ctx.request_repaint();
    }
    let motion = matches!(on.look.settings, Settings::Motion(_));
    if on.offer.required.object_time || motion {
        let previous = on.look.preview_pose;
        let mut scrub = previous.is_some();
        if ui.checkbox(&mut scrub, tr("Inspect motion poses")).changed() {
            on.look.preview_pose = scrub.then_some(0);
            if scrub {
                on.look.preview_frame = None;
            }
        }
        if let Some(i) = &mut on.look.preview_pose {
            ui.add(egui::Slider::new(i, 0..=LayerLook::POSES - 1).text(tr("Pose")));
            ui.label(tr(if motion {
                "Only the selected layers move in this preview. The playhead stays fixed. Apply writes the full motion."
            } else {
                "Only the solids move in this preview. The playhead stays fixed. Apply writes the full motion."
            }));
        }
        if on.look.preview_pose != previous {
            on.dirty = true;
            ctx.request_repaint();
        }
    }
}

fn settings(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, on: &mut Enabled, act: &mut Option<Act>) {
    ui.scope_builder(egui::UiBuilder::new().scope_id(on.scope.with("settings")), |ui| settings_body(app, ui, t, on, act));
}

fn settings_body(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, on: &mut Enabled, act: &mut Option<Act>) {
    let ctx = ui.ctx().clone();
    if act.is_some() {
        ui.disable();
    }
    if matches!(on.look.settings, Settings::Motion(_)) && motion_keys(app, ui, t, &mut on.look) {
        on.dirty = true;
        ctx.request_repaint();
    }
    if let Some(paint) = &mut on.paint {
        on.dirty |= paint.show(ui, &mut on.look);
    }

    if on.look.supports_curve() {
        let mut enabled = on.look.curve.is_some();
        let toggle = ui.checkbox(&mut enabled, tr("Use one curve for selected keys"));
        app.auto.add("dialog.pluginPackage.curve", toggle.rect, "Use one curve for selected keys");
        if toggle.changed() {
            on.look.curve = enabled.then(Default::default);
            #[cfg(not(target_arch = "wasm32"))]
            on.preset_files.reset();
        }
        let mut changed = toggle.changed();
        if let Some(curve) = &mut on.look.curve {
            ui.label(tr("This replaces package influences. Select both ends for the full curve. Unselected neighbours keep their handles."));
            let id = ("effectcraft.plugin.ease", &on.offer.status.digest, on.grant.curve_selection());
            changed |= effectcraft_engine::commands::plugin_review::easing_panel!(ui, id, curve);
        }
        if changed {
            on.dirty = true;
            ctx.request_repaint();
        }
    }
    if on.look.curve.is_none() && !on.look.custom.is_empty() {
        ui.label(tr("Package controls"));
        if !on.offer.variations.is_empty() {
            ui.menu_button(tr("Variations"), |ui| {
                for choice in &on.offer.variations {
                    if ui.add_enabled(choice.values() != on.look.custom.as_slice(), egui::Button::new(choice.name.as_str())).clicked() {
                        on.dirty |= choice.select(&mut on.look.custom);
                        ctx.request_repaint();
                        ui.close();
                    }
                }
            });
        }
        if effectcraft_engine::commands::plugin_review::color_panel!(ui, &on.offer, &mut on.look.custom, |ui, rgb, label| {
            crate::color_picker::srgb_color_button(ui, rgb).labelled_by(label).changed()
        }) {
            on.dirty = true;
            ctx.request_repaint();
        }
        let stable_id = ("effectcraft.plugin.controls", &on.offer.status.id, &on.offer.status.digest);
        let controls = on.offer.controls.as_slice();
        let values = on.look.custom.as_mut_slice();
        if effectcraft_engine::commands::plugin_review::control_panel!(ui, stable_id, controls, values)
            | effectcraft_engine::commands::plugin_review::preference_panel!(ui, &on.offer.status, controls, values)
        {
            on.dirty = true;
            ctx.request_repaint();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !blocked(app) && app.dialog.is_none() && act.is_none() {
            let result = preset_files!(ui, &mut on.preset_files, &on.offer.status, controls, values);
            if result.changed {
                on.dirty = true;
                ctx.request_repaint();
            }
            if let Some(request) = result.picker {
                *act = Some(Act::ChoosePreset(request));
            }
        }
        ui.separator();
    }
    // Optional controls and preset review can insert rows before these fields.
    let native = ui.scope_builder(egui::UiBuilder::new().scope_id(on.scope.with("native")), |ui| controls(app, ui, &mut on.look));
    let placement = ui.scope_builder(egui::UiBuilder::new().scope_id(on.scope.with("placement")), |ui| placement(app, ui, t, on));
    if native.inner || placement.inner {
        on.dirty = true;
        ctx.request_repaint();
    }

    ui.collapsing(tr("Package details"), |ui| package_rows(ui, t, &on.offer, on.offer.layer_name().ok()));
}

pub fn show(app: &mut EffectcraftApp, ctx: &egui::Context, t: &Tokens) {
    let Some(mut flow) = app.plugin_package.take() else {
        app.dialog = None;
        return;
    };
    if let Flow::Offered { offer, .. } = &flow
        && !offer.is_current(&app.session.plugin_review)
    {
        flow = Flow::Choose { error: Some(tr("The package changed. Choose a package to review again.").to_string()) };
    }
    let automated = hide_review(app);
    let mut act: Option<Act> = None;
    let height = match &flow {
        Flow::Choose { error: None } | Flow::Picking(..) => 205.0,
        Flow::Choose { .. } => 300.0,
        _ => 640.0,
    };
    super::dialogs::modal_vertical(ctx, "Plugin Package", vec2(560.0, height), t, |ui| {
        if automated {
            ui.label(tr("Package reviews are private during automation."));
            return;
        }
        let error = match &mut flow {
            Flow::Cleanup(dialog) => dialog.show(app, ui, &mut act),
            Flow::Inspection(dialog) => dialog.show(app, ui, &mut act),
            Flow::Scene(scene) => scene.show(app, ui, &mut act),
            Flow::Track(track) => track.show(app, ui, &mut act),
            Flow::Card(card) => card.show(app, ui, &mut act),
            Flow::Picking(_, picker) => {
                ui.label(tr(match picker {
                    Picker::Package => "Waiting for a package…",
                    Picker::Mesh(_) => "Waiting for an OBJ…",
                    Picker::Picture(_) => "Waiting for a new QOI file…",
                    Picker::Cue(..) => "Waiting for a cue source…",
                    Picker::Art(..) => "Waiting for a path file…",
                    Picker::Track(..) => "Waiting for a track file…",
                    #[cfg(not(target_arch = "wasm32"))]
                    Picker::Preset(..) => "Waiting for a preset file…",
                    Picker::Folder => "Waiting for a folder…",
                }));
                #[cfg(not(target_arch = "wasm32"))]
                if matches!(picker, Picker::Preset(..)) && !automated && !app.file_dialogs.any() && ui.button(tr("Retry picker")).clicked() {
                    act = Some(Act::RetryPreset);
                }
                None
            }
            Flow::Choose { error } => {
                ui.label(
                    egui::RichText::new(tr("Choose a package to review its identity and permissions. It stays off until you enable it for the selection."))
                        .color(t.tab_text_active),
                );
                error.clone()
            }
            Flow::Offered { offer, error, camera } => {
                package_rows(ui, t, offer, None);
                if offer.required.optics {
                    ui.label(tr("Applies the passes in linear light. The saved effect has editable Strength. Up to 9,437,184 pixels per buffer."));
                } else if matches!(offer.settings, Settings::Grade { .. }) {
                    ui.label(tr("Embeds a 3D table in Color Grading. The table clips RGB outside the SDR range."));
                }
                if let Settings::Timing(timing) = offer.settings {
                    ui.strong(timing.mode.label());
                    if timing.mode.uses_frames() {
                        ui.label(format!("Maximum shift or gap · {:+} frames", timing.frames));
                    }
                    match offer.layer_names() {
                        Ok(names) => ui.label(format!("Layer selection ({}) · {}", names.len(), names.join(" → "))),
                        Err(reason) => ui.label(tr(reason)),
                    };
                    if timing.mode.keys() {
                        ui.label(format!("{} selected keys · Position, Rotation, Scale or Opacity", offer.selected_key_count()));
                        if timing.mode.transfer() {
                            ui.label(tr("The first selected key supplies the other selected keys. Inspect the source and destinations before Apply."));
                        }
                    } else {
                        ui.label(tr("Layer timing also moves or trims any audio belonging to those layers."));
                    }
                    if timing.reverse {
                        ui.label(tr("Use reverse selection order."));
                    }
                }
                if let Settings::Motion(motion) = offer.settings {
                    if offer.required.layer_contacts {
                        ui.label(tr("After Enable, simulate circular contacts at selected layer pivots. Selection order connects the springs. Apply bakes 33 poses before your key spacing choice. Layer outlines and pixels are ignored."));
                    }
                    if motion.text_only {
                        let mut units = offer.motion_units();
                        ui.horizontal(|ui| {
                            ui.label(tr("Animate"));
                            for (index, choice) in MotionUnits::ALL.into_iter().enumerate() {
                                let r = ui.radio_value(&mut units, choice, tr(choice.label()));
                                app.auto.add(&format!("dialog.pluginPackage.units{index}"), r.rect, choice.label());
                            }
                        });
                        if units != offer.motion_units() {
                            match app.session.plugin_motion_offer(units) {
                                Ok(next) => {
                                    *offer = next;
                                    *error = None;
                                }
                                Err(e) => *error = Some(e),
                            }
                        }
                    }
                    let units = offer.motion_units();
                    match offer.layer_names() {
                        Ok(names) => ui.label(format!("{} ({}/{MOTION_LIMIT}) {}", tr("Selected layers in order"), names.len(), names.join(" → "))),
                        Err(reason) => ui.label(tr(reason)),
                    };
                    ui.add_space(6.0);
                    if units == MotionUnits::Layers {
                        if motion.text_only {
                            ui.label(tr("Text layers only."));
                        }
                        ui.label(tr("Adds up to 33 editable keys per changing Position or Opacity track over the first layer’s visible frames. Offsets are in composition pixels."));
                        ui.label(
                            egui::RichText::new(tr(
                                "Refuses parented layers, separate Position dimensions and any Position or Opacity keys or expressions. Existing keys are never replaced.",
                            ))
                            .color(t.text_dim),
                        );
                    } else {
                        if let Ok(count) = offer.motion_count() {
                            ui.label(format!("{} {count}", tr(if units == MotionUnits::Words { "Words to animate:" } else { "Characters to animate:" })));
                        }
                        ui.label(tr("Adds one native text animator per unit, in reading order, after the layer's own. Each animator's Index range selects its unit; its Position and Opacity carry that unit's track, spanning the layer's visible frames. Offsets are in the text layer's own pixels."));
                        ui.label(
                            egui::RichText::new(tr(
                                "Select one text layer with at most 12 units, no text animators and no Source Text keys or expression. Changing this choice needs a new Enable.",
                            ))
                            .color(t.text_dim),
                        );
                    }
                    ui.label(egui::RichText::new(format!("{} {MOTION_KEYS}", tr("Most keys one Motion writes:"))).color(t.text_dim));
                } else {
                    match offer.layer_name() {
                        Ok(name) => ui.label(format!("{} {name}", tr("Selected layer"))),
                        Err(reason) => ui.label(tr(reason)),
                    };
                    ui.add_space(6.0);
                }
                if let Settings::Formation(layout) = offer.settings {
                    ui.label(format!("{} · {}", layout.count, tr("new 3D layers above the selection")));
                    ui.horizontal_wrapped(|ui| {
                        let pick = ui.button(tr("Choose OBJ…"));
                        app.auto.add("dialog.pluginPackage.chooseMesh", pick.rect, "Choose OBJ…");
                        if pick.clicked() {
                            act = Some(Act::ChooseMesh);
                        }
                        if let Some((vertices, triangles)) = offer.mesh_counts() {
                            ui.label(format!("{vertices} {} · {triangles} {}", tr("vertices"), tr("triangles per copy")));
                            let clear = ui.button(tr("Use package solid"));
                            app.auto.add("dialog.pluginPackage.clearMesh", clear.rect, "Use package solid");
                            if clear.clicked() {
                                offer.clear_mesh();
                                *error = None;
                            }
                        } else {
                            ui.label(format!("{} · {:?}", tr("Package solid"), layout.shape));
                        }
                    });
                    ui.weak(tr("EffectCraft reads one local OBJ up to 512 KiB. Apply embeds its geometry. The package receives no file access."));
                    if offer.required.simulation {
                        ui.label(tr("Physics runs once per preview over 33 samples. Each changing property gets 33 editable keys from the first frame to the last visible frame."));
                    } else if offer.required.object_time {
                        ui.label(tr("Each changing property gets 33 editable keys from the first frame to the last visible frame."));
                    }
                    camera_choice(app, ui, t, offer, camera);
                } else if matches!(offer.settings, Settings::Timing(_)) {
                    ui.weak(tr("Enable to preview any composition frame privately. Apply writes the listed changes in one undo step."));
                } else if matches!(offer.settings, Settings::Motion(_)) {
                    ui.label(
                        egui::RichText::new(tr("Enable to preview the motion on the selected layers. Apply adds the keys in one undo step.")).color(t.text_dim),
                    );
                } else {
                    ui.label(egui::RichText::new(tr("Enable to preview this effect on the selected layer. Apply adds one editable effect.")).color(t.text_dim));
                }
                error.clone()
            }
            Flow::Enabled(_) | Flow::Stale(_) => None,
        };
        if let Some(e) = error {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("⚠ {e}")).color(t.danger));
        }
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            let mut button = |ui: &mut egui::Ui, id: &str, label: &str, primary: bool, enabled: bool, then: Act| {
                let text = egui::RichText::new(tr(label));
                let b = if primary { egui::Button::new(text.color(Color32::WHITE)).fill(t.accent) } else { egui::Button::new(text) };
                let r = ui.add_enabled(enabled, b);
                app.auto.add(id, r.rect, label);
                if r.clicked() {
                    act = Some(then);
                }
            };
            match &flow {
                Flow::Choose { .. } | Flow::Picking(..) => {}
                Flow::Card(_) | Flow::Scene(_) | Flow::Track(_) | Flow::Inspection(_) | Flow::Cleanup(_) => {}
                Flow::Offered { offer, error, camera } => {
                    if error.is_some() || offer.layer_name().is_err() {
                        button(ui, "dialog.pluginPackage.review", "Review Again", false, true, Act::ReviewAgain);
                    } else if matches!(offer.settings, Settings::Timing(t) if t.mode.keys()) {
                        button(ui, "dialog.pluginPackage.enable", "Enable for Selected Keys", true, true, Act::Enable);
                    } else if matches!(offer.settings, Settings::Motion(_) | Settings::Timing(_)) {
                        button(ui, "dialog.pluginPackage.enable", "Enable for Selected Layers", true, true, Act::Enable);
                    } else if *camera {
                        button(ui, "dialog.pluginPackage.enable", "Enable for Selected Layer and Camera", true, true, Act::Enable);
                    } else {
                        button(ui, "dialog.pluginPackage.enable", "Enable for Selected Layer", true, true, Act::Enable);
                    }
                }
                Flow::Enabled(_) | Flow::Stale(_) => {}
            }
            if !matches!(flow, Flow::Picking(..)) {
                button(ui, "dialog.pluginPackage.choose", "Choose Package...", matches!(flow, Flow::Choose { .. }), true, Act::Choose);
                button(ui, "dialog.pluginPackage.browse", "Browse Plugin Library", false, true, Act::Browse);
            }
            button(ui, "dialog.pluginPackage.cancel", "Cancel", false, true, Act::Cancel);
            if matches!(flow, Flow::Picking(..)) {
                return;
            }
            button(ui, "dialog.pluginPackage.bundled", "Use Bundled Beacon", false, true, Act::Bundled);
            button(ui, "dialog.pluginPackage.drift", "Use Bundled Drift", false, true, Act::Drift);
            button(ui, "dialog.pluginPackage.formation", "Use Bundled Formation", false, true, Act::Formation);
            button(ui, "dialog.pluginPackage.grade", "Use Bundled Grade", false, true, Act::Grade);
        });
    });
    if automated {
        act = None;
    } else if (act.is_none() || matches!(flow, Flow::Cleanup(_))) && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        act = Some(Act::Cancel);
    }
    app.plugin_package = Some(flow);
    dispatch(app, act);
}

fn dispatch(app: &mut EffectcraftApp, act: Option<Act>) {
    if matches!(act, Some(Act::Drift | Act::Formation | Act::Grade | Act::Bundled)) {
        app.plugin_package = None;
        app.session.plugin_review_clear();
    }
    match act {
        None => {}
        Some(Act::Cancel) => {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(Flow::Picking(serial, Picker::Preset(..))) = &app.plugin_package {
                let serial = *serial;
                answered(app, Some(serial), Ok(Vec::new()));
                return;
            }
            app.plugin_package = None;
            app.dialog = None;
        }
        Some(Act::Browse) => {
            app.plugin_package = None;
            app.dialog = None;
            app.show_panel(WORKSPACE);
        }
        Some(Act::Choose) => choose(app, Picker::Package),
        #[cfg(not(target_arch = "wasm32"))]
        Some(Act::ChoosePreset(request)) => {
            if !blocked(app) && app.dialog.is_none() && app.ui.dock.is_open(WORKSPACE) && request.live() {
                check_selection(app);
                if matches!(app.plugin_package, Some(Flow::Enabled(_)))
                    && let Some(Flow::Enabled(on)) = app.plugin_package.take()
                {
                    choose(app, Picker::Preset(on, request));
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Some(Act::RetryPreset) => {
            sync(app);
            if !blocked(app)
                && app.dialog == Some(Dialog::PluginPackage)
                && !app.file_dialogs.any()
                && let Some(Flow::Picking(_, Picker::Preset(_, request))) = &app.plugin_package
                && request.live()
                && let Some(Flow::Picking(_, picker)) = app.plugin_package.take()
            {
                choose(app, picker);
            }
        }
        Some(Act::ChoosePicture) => {
            if !blocked(app)
                && let Some(Flow::Scene(dialog)) = app.plugin_package.take()
            {
                choose(app, Picker::Picture(dialog));
            }
        }
        Some(Act::ChooseCue(kind)) => {
            if !blocked(app)
                && let Some(Flow::Scene(dialog)) = app.plugin_package.take()
            {
                choose(app, Picker::Cue(dialog, kind));
            }
        }
        Some(Act::SaveTrack) => {
            if !blocked(app)
                && let Some(Flow::Track(mut dialog)) = app.plugin_package.take()
            {
                dialog.save(app);
                app.plugin_package = Some(Flow::Track(dialog));
            }
        }
        Some(Act::ChooseTrack(export)) => {
            if !blocked(app)
                && let Some(Flow::Track(dialog)) = app.plugin_package.take()
            {
                choose(app, Picker::Track(dialog, export));
            }
        }
        Some(Act::ChooseArt(export)) => {
            if !blocked(app)
                && let Some(Flow::Scene(dialog)) = app.plugin_package.take()
            {
                choose(app, Picker::Art(dialog, export));
            }
        }
        Some(Act::ChooseMesh) => {
            if matches!(&app.plugin_package, Some(Flow::Offered { offer, .. }) if matches!(offer.settings, Settings::Formation(_)))
                && let Some(previous) = app.plugin_package.take()
            {
                choose(app, Picker::Mesh(Box::new(previous)));
            }
        }
        Some(Act::Drift) => {
            let result = app.session.plugin_review_import_bundled_drift();
            imported(app, result);
        }
        Some(Act::Formation) => {
            let result = app.session.plugin_review_import_bundled_formation();
            imported(app, result);
        }
        Some(Act::Grade) => {
            let result = app.session.plugin_review_import_bundled_grade();
            imported(app, result);
        }
        Some(Act::Bundled) => {
            let result = app.session.plugin_review_import_bundled_beacon();
            imported(app, result);
        }
        Some(Act::ConfirmRemoval) => {
            if !blocked(app)
                && app.dialog == Some(Dialog::PluginPackage)
                && matches!(app.plugin_package, Some(Flow::Cleanup(_)))
                && let Some(Flow::Cleanup(dialog)) = app.plugin_package.take()
            {
                match dialog.confirm(app) {
                    Ok(()) => {
                        app.ui.status = tr("Composition marker removed. Undo restores it.").to_string();
                        app.dialog = None;
                    }
                    Err(error) => app.plugin_package = Some(Flow::Choose { error: Some(error) }),
                }
            }
        }
        Some(Act::Apply) if matches!(app.plugin_package, Some(Flow::Track(_))) => {
            if let Some(Flow::Track(mut track)) = app.plugin_package.take() {
                match track.apply(app) {
                    Ok(()) => {
                        app.ui.status = tr("Corner Pin keys added. Undo removes the effect.").to_string();
                        app.dialog = None;
                    }
                    Err(error) => app.plugin_package = Some(Flow::Choose { error: Some(error) }),
                }
            }
        }
        Some(Act::Apply) if matches!(app.plugin_package, Some(Flow::Scene(_))) => {
            if let Some(Flow::Scene(mut scene)) = app.plugin_package.take() {
                match scene.apply(app) {
                    Ok(()) => {
                        app.ui.status = tr("Scene operation completed.").to_string();
                        app.dialog = None;
                    }
                    Err(error) => app.plugin_package = Some(Flow::Choose { error: Some(error) }),
                }
            }
        }
        Some(Act::Apply) if matches!(app.plugin_package, Some(Flow::Card(_))) => {
            if let Some(Flow::Card(mut card)) = app.plugin_package.take() {
                match card.apply(app) {
                    Ok(()) => {
                        app.ui.status = tr("Instance updated. Undo restores the previous overrides.").to_string();
                        app.dialog = None;
                    }
                    Err(error) => {
                        app.plugin_package = Some(Flow::Choose { error: Some(error) });
                    }
                }
            }
        }
        Some(Act::Enable) => enable(app),
        Some(Act::ReviewAgain) => review(app),
        Some(Act::Reset) => {
            if let Some(Flow::Enabled(on)) = &mut app.plugin_package {
                #[cfg(not(target_arch = "wasm32"))]
                on.preset_files.reset();
                on.look = LayerLook::from_grant(&on.offer, &on.grant);
                if let Some(paint) = &mut on.paint {
                    paint.reset(&mut on.look);
                }
                on.stage.reset_controls();
                on.preview = None;
                on.error = None;
                on.dirty = true;
                on.reconcile();
            }
        }
        Some(Act::Apply) => apply(app),
    }
}

/// The Enable click: the only place that asks the kit for a grant.
fn enable(app: &mut EffectcraftApp) {
    let (offer, camera) = match app.plugin_package.take() {
        Some(Flow::Offered { offer, camera, .. }) => (offer, camera),
        other => {
            app.plugin_package = other;
            return;
        }
    };
    let layer = offer.selected_layers().first().copied().unwrap_or_default();
    app.show_panel(WORKSPACE);
    if !app.ui.dock.is_open(WORKSPACE) {
        app.plugin_package = Some(Flow::Offered { offer, error: Some(app.ui.status.clone()), camera });
        return;
    }
    let granted = app.session.plugin_layer_enable(&offer, camera).and_then(|grant| {
        let paint = app.session.plugin_layer_brushes(&grant)?.map(paint::Paint::new);
        Ok((grant, paint))
    });
    app.plugin_package = Some(match granted {
        Ok((grant, paint)) => {
            static NEXT_SCOPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            app.dialog = None;
            Flow::Enabled(Box::new(Enabled {
                scope: egui::Id::unique(("effectcraft.plugin", NEXT_SCOPE.fetch_add(1, Ordering::Relaxed))),
                layer,
                paint,
                #[cfg(not(target_arch = "wasm32"))]
                preset_files: PresetFiles::default(),
                stage: view::Stage::new(offer.settings, &offer.controls, offer.field.is_some(), app.session.plugin_layer_frames(&grant).ok()),
                look: LayerLook::from_grant(&offer, &grant),
                submitted: None,
                offer,
                grant,
                preview: None,
                pending: None,
                dirty: true,
                error: None,
            }))
        }
        Err(e) => Flow::Offered { offer, error: Some(e), camera },
    });
}

/// Apply: one undo step, the grant spent. A refusal keeps the dialog open with the reason.
fn apply(app: &mut EffectcraftApp) {
    if blocked(app) || !matches!(&app.plugin_package, Some(Flow::Enabled(on)) if on.ready()) {
        return;
    }
    let Some(Flow::Enabled(on)) = app.plugin_package.take() else { return };
    let Enabled { offer, grant, look, .. } = *on;
    let camera = grant.uses_camera();
    let units = grant.motion_units();
    match app.session.plugin_layer_apply(grant, &look) {
        Ok(_) => {
            app.ui.status = if matches!(look.settings, Settings::Timing(_)) {
                tr("Timeline changes applied. Undo restores the previous timing and keys.").to_string()
            } else if matches!(look.settings, Settings::Motion(_)) && units != MotionUnits::Layers {
                tr("Text animators added. Undo removes them.").to_string()
            } else if matches!(look.settings, Settings::Motion(_)) {
                tr("Motion keys added. Undo removes them.").to_string()
            } else if matches!(look.settings, Settings::Formation(_)) {
                if camera {
                    tr("3D layers added in front of the camera. Undo removes this formation.").to_string()
                } else {
                    tr("3D layers added. Undo removes this formation.").to_string()
                }
            } else {
                tr("Effect added. Undo removes it.").to_string()
            };
            app.dialog = None;
        }
        Err(e) => {
            app.dialog = Some(Dialog::PluginPackage);
            app.plugin_package = Some(Flow::Offered { offer, error: Some(format!("{e} {}", tr("Enable again to retry."))), camera });
        }
    }
}

fn refresh(app: &mut EffectcraftApp, ctx: &egui::Context, on: &mut Enabled) {
    on.reconcile();
    if let Some(job) = &on.pending {
        let Some(result) = job.task.poll() else { return };
        let (key, original, stopped) = (job.key, job.original, job.superseded);
        on.pending = None;
        ctx.request_repaint();
        let texture = |name: &str, pixels: egui::ColorImage, previous: Option<egui::TextureHandle>| {
            if let Some(mut handle) = previous {
                handle.set(pixels, egui::TextureOptions::LINEAR);
                handle
            } else {
                ctx.load_texture(name, pixels, egui::TextureOptions::LINEAR)
            }
        };
        match result {
            _ if stopped => {}
            Ok(shot) if original => on.stage.keep_original(key, texture("plugin-package-original", shot.pixels, None)),
            Err(e) if original => on.stage.note = Some(format!("{} {e}", tr("The original frame could not be rendered."))),
            _ if on.dirty => {}
            Ok(Shot { pixels, frame }) => {
                let texture = texture("plugin-package-preview", pixels, on.preview.take().map(|old| old.texture));
                on.preview = Some(view::Shown {
                    texture,
                    report: frame.report,
                    gpu_report: frame.gpu_report,
                    comp: frame.comp,
                    key,
                    frame: frame.frame,
                    light: frame.light,
                });
            }
            Err(e) => on.error = Some(e),
        }
    }
    let wake = ctx.clone();
    let wake = move || wake.request_repaint();
    let background = app.session.active_comp().map_or([0.0; 3], |c| c.background);
    if on.dirty {
        on.submitted = Some(on.look.clone());
        on.dirty = false;
        on.error = None;
        let key = on.look.preview_frame;
        match app
            .session
            .plugin_layer_job(&on.grant, &on.look, PREVIEW_SIDE)
            .and_then(|work| Job::start(work, wake, key, Some(&on.offer.status.digest), background))
        {
            Ok(job) => on.pending = Some(job),
            Err(e) => on.error = Some(e),
        }
    } else if on.error.is_none() && on.stage.note.is_none() && on.stage.wants_original(&on.look) {
        let key = on.look.preview_frame;
        match app.session.plugin_layer_original_job(&on.grant, &on.look, PREVIEW_SIDE).and_then(|work| Job::start(work, wake, key, None, background)) {
            Ok(job) => on.pending = Some(job),
            Err(e) => on.stage.note = Some(e),
        }
    }
}

/// The package's identity and permission, and whether it is on (`layer`: on for that layer).
fn package_rows(ui: &mut egui::Ui, t: &Tokens, offer: &Offer, layer: Option<&str>) {
    let status = &offer.status;
    let [major, minor, patch] = status.version;
    let state = match layer {
        Some(name) => format!("{} {name}", tr("On for")),
        None => tr("Off").to_string(),
    };
    egui::Grid::new("plugin-package-rows").num_columns(2).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
        for (label, value) in [
            ("Package", status.id.clone()),
            ("Version", format!("{major}.{minor}.{patch}")),
            ("Digest", status.digest.clone()),
            ("Permission", offer.permission.to_string()),
            ("State", state),
        ] {
            ui.label(egui::RichText::new(tr(label)).color(t.text_dim));
            let text = egui::RichText::new(value).color(t.tab_text_active);
            ui.add(egui::Label::new(if label == "Digest" { text.font(Tokens::mono(11.0)) } else { text }).wrap());
            ui.end_row();
        }
    });
    if let Some(summary) = offer.field_summary() {
        ui.label(summary);
    }
}

/// Before Enable, a Formation can stay in composition space or be placed against the active
/// camera. Choosing the camera is part of the consent. The editor only names it here; the
/// package never sees it.
fn camera_choice(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, offer: &Offer, camera: &mut bool) {
    let Some(state) = offer.camera() else { return };
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tr("Placement")).color(t.text_dim));
    let r = ui.radio_value(camera, false, tr("Composition space, around the composition center as authored"));
    app.auto.add("dialog.pluginPackage.placeComposition", r.rect, "Composition space");
    match state {
        Ok(found) => {
            let r = ui.radio_value(camera, true, format!("{} {}", tr("In front of the active camera:"), found.name));
            app.auto.add("dialog.pluginPackage.placeCamera", r.rect, "In front of the active camera");
            if *camera {
                ui.label(
                    egui::RichText::new(tr("Enable also lets EffectCraft read this camera's position, orientation and zoom at this frame, and across the layer's span if you choose Follow. Camera data stays in EffectCraft. The package program never receives it. Moving or switching the camera needs a new review."))
                        .color(t.text_dim),
                );
            }
        }
        Err(reason) => {
            *camera = false;
            ui.label(egui::RichText::new(format!("{} {}", tr("Camera placement is unavailable."), tr(reason))).color(t.text_dim));
        }
    }
}

/// Formation placement after Enable: camera distance, turning and following for a camera
/// grant, then the group null and round-solid detail for every Formation.
fn placement(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, on: &mut Enabled) -> bool {
    let Settings::Formation(layout) = on.look.settings else { return false };
    let look = &mut on.look;
    let mut changed = false;
    let flag = |app: &mut EffectcraftApp, ui: &mut egui::Ui, id: &str, label: &str, value: &mut bool| {
        let r = ui.checkbox(value, tr(label));
        app.auto.add(&format!("dialog.pluginPackage.{id}"), r.rect, label);
        r.changed()
    };
    if let Some(focal) = on.grant.camera_focal() {
        let Some(Ok(camera)) = on.offer.camera() else { return false };
        ui.separator();
        ui.label(format!("{} {} · {:.0} px", tr("Camera"), camera.name, focal));
        let range = CameraLook::range(focal);
        ui.horizontal_wrapped(|ui| {
            if range.start() == range.end() {
                ui.label(format!("{} {:.0} px", tr("Distance from camera"), range.start()));
                return;
            }
            let slider = egui::Slider::new(&mut look.camera.distance, range.clone()).logarithmic(true).suffix(" px").text(tr("Distance from camera"));
            let r = ui.add(slider);
            app.auto.add("dialog.pluginPackage.cameraDistance", r.rect, "Distance from camera");
            changed |= r.changed();
            let r = ui.button(tr("Focal Plane"));
            app.auto.add("dialog.pluginPackage.cameraFocalPlane", r.rect, "Focal Plane");
            if r.clicked() {
                look.camera.distance = focal.clamp(*range.start(), *range.end());
                changed = true;
            }
        });
        ui.label(
            egui::RichText::new(tr("Solids keep their framing at any distance. Distance changes their depth, parallax, lighting and size in the world."))
                .color(t.text_dim),
        );
        changed |= flag(app, ui, "cameraFace", "Turn solids with the camera", &mut look.camera.face);
        changed |= flag(app, ui, "cameraFollow", "Follow the camera across the layer's span", &mut look.camera.follow);
        if look.camera.follow {
            ui.label(tr("Samples the camera at 33 times from the first to the last visible frame. A moving camera's path becomes keys, so fast moves between samples can drift slightly."));
        }
    }
    ui.separator();
    changed |= flag(app, ui, "group", "Group under a 3D null", &mut look.solids.group);
    if look.solids.group {
        ui.label(tr(if on.grant.uses_camera() {
            "The null sits at the aim point and turns with the camera. Move, rotate or scale it to adjust the whole formation."
        } else {
            "The null sits at the composition center. Move, rotate or scale it to adjust the whole formation."
        }));
    }
    if let Some(refusal) = motion_refusal(&layout, false, look.camera.follow && on.grant.uses_camera(), look.solids.group) {
        ui.label(egui::RichText::new(tr(&refusal)).color(t.danger));
    }
    ui.separator();
    let solids = &mut look.solids;
    if let Some((vertices, triangles)) = on.offer.mesh_counts() {
        ui.label(format!("{} · {vertices} {} · {triangles} {}", tr("Embedded mesh"), tr("vertices"), tr("triangles per copy")));
        if on.offer.required.simulation {
            changed |= flag(app, ui, "fitMeshCollisions", "Fit collision spheres to mesh", &mut solids.fit_mesh_collisions);
            ui.label(tr(if solids.fit_mesh_collisions {
                "Each sphere reaches the farthest vertex after stretch and variation. Links have no collision surface."
            } else {
                "Spheres use package sizes and ignore the mesh, proportions and variation."
            }));
            changed |= flag(app, ui, "meshFloor", "Use mesh for floor contact", &mut solids.mesh_floor);
            ui.label(tr(if solids.mesh_floor {
                "The lowest mesh vertex sets floor contact. Copies still collide as spheres. For camera placement, turn solids with the camera."
            } else {
                "Spheres set floor contact. Flat or stretched meshes can float or cross the floor."
            }));
        }
    } else {
        let geometry_label = |form: Form| {
            if form == Form::Reviewed { format!("{} · {:?}", tr(form.label()), layout.shape) } else { tr(form.label()).to_string() }
        };
        let r = egui::ComboBox::from_label(tr("Geometry")).selected_text(geometry_label(solids.form)).show_ui(ui, |ui| {
            let mut picked = false;
            for form in Form::choices(layout.shape) {
                picked |= ui.selectable_value(&mut solids.form, form, geometry_label(form)).changed();
            }
            picked
        });
        app.auto.add("dialog.pluginPackage.form", r.response.rect, "Geometry");
        changed |= r.inner.unwrap_or(false);
    }
    if solids.form == Form::Ring {
        let r = ui.add(egui::Slider::new(&mut solids.tube, SolidLook::TUBE).text(tr("Ring thickness")));
        app.auto.add("dialog.pluginPackage.ringTube", r.rect, "Ring thickness");
        changed |= r.changed();
    }
    for (axis, (id, label)) in [("stretchX", "Width proportion"), ("stretchY", "Height proportion"), ("stretchZ", "Depth proportion")].into_iter().enumerate() {
        let r = ui.add(egui::Slider::new(&mut solids.stretch[axis], SolidLook::STRETCH).logarithmic(true).text(tr(label)));
        app.auto.add(&format!("dialog.pluginPackage.{id}"), r.rect, label);
        changed |= r.changed();
    }
    let r = ui.add(egui::Slider::new(&mut solids.variation, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).text(tr("Variation")));
    app.auto.add("dialog.pluginPackage.variation", r.rect, "Variation");
    changed |= r.changed();
    if solids.variation > 0.0 {
        let r = ui.add(egui::Slider::new(&mut solids.seed, 0..=u16::MAX).text(tr("Variation seed")));
        app.auto.add("dialog.pluginPackage.variationSeed", r.rect, "Variation seed");
        changed |= r.changed();
    }
    let r = egui::ComboBox::from_label(tr("Links")).selected_text(tr(solids.links.label())).show_ui(ui, |ui| {
        let mut picked = false;
        for links in Links::ALL {
            picked |= ui.selectable_value(&mut solids.links, links, tr(links.label())).changed();
        }
        picked
    });
    app.auto.add("dialog.pluginPackage.links", r.response.rect, "Links");
    changed |= r.inner.unwrap_or(false);
    if solids.links != Links::None {
        let r = ui.add(
            egui::Slider::new(&mut solids.link_width, SolidLook::LINK_WIDTH).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).text(tr("Link thickness")),
        );
        app.auto.add("dialog.pluginPackage.linkWidth", r.rect, "Link thickness");
        changed |= r.changed();
        ui.label(
            egui::RichText::new(tr("Tubes join the solids in the package's order, from center to center, and follow them through every pose."))
                .color(t.text_dim),
        );
    }
    let most = solids.max_smoothness(layout.shape, layout.count);
    if solids.smoothness > most {
        solids.smoothness = most;
        changed = true;
    }
    if solids.uses_segments(layout.shape, layout.count) {
        let r = ui.add(egui::Slider::new(&mut solids.smoothness, *SolidLook::SMOOTHNESS.start()..=most).text(tr("Round segments")));
        app.auto.add("dialog.pluginPackage.smoothness", r.rect, "Round segments");
        changed |= r.changed();
        if most < *SolidLook::SMOOTHNESS.end() {
            ui.label(egui::RichText::new(format!("{} {most}", tr("Segment limit for these solids and links:"))).color(t.text_dim));
        }
    }
    let follow = look.camera.follow && on.grant.uses_camera();
    let budget = look.solids.budget(layout.shape, layout.count, on.offer.required.object_time, follow);
    let over = budget.keys > KEY_BUDGET || budget.facets > SolidLook::FACETS;
    ui.label(
        egui::RichText::new(format!(
            "{} {} · {} {} / {} · {} {} / {KEY_BUDGET}",
            tr("Layers"),
            budget.layers,
            tr("Facets"),
            budget.facets,
            SolidLook::FACETS,
            tr("Keys at most"),
            budget.keys,
        ))
        .color(if over { t.danger } else { t.text_dim }),
    );
    if budget.facets > SolidLook::FACETS {
        ui.label(egui::RichText::new(tr("Too many facets. Remove links or choose a simpler mesh.")).color(t.danger));
    }
    if budget.keys > KEY_BUDGET {
        ui.label(egui::RichText::new(tr("Too many keys for moving solids with links. Choose no links or review fewer solids.")).color(t.danger));
    }
    changed
}

/// Native controls over `look`, in the kit's ranges. Returns whether one changed.
fn controls(app: &mut EffectcraftApp, ui: &mut egui::Ui, look: &mut LayerLook) -> bool {
    if let Settings::Drift(p) = &mut look.settings {
        let mut changed = ui.add(egui::Slider::new(&mut p.seed, 0..=65535).text(tr("Seed"))).changed();
        let r = ui.add(egui::Slider::new(&mut p.count, 1..=DRIFT_LIMIT).text(tr("Particles")));
        app.auto.add("dialog.pluginPackage.particles", r.rect, "Particles");
        changed |= r.changed();
        changed |= ui.add(egui::Slider::new(&mut p.speed, 0.0..=1.0).text(tr("Speed"))).changed();
        changed |= ui.add(egui::Slider::new(&mut p.drag, 0.0..=20.0).text(tr("Drag"))).changed();
        changed |= ui.add(egui::Slider::new(&mut p.seconds, 0.0..=8.0).text(tr("Simulation seconds"))).changed();
        changed |= ui.add(egui::Slider::new(&mut p.size, 0.0..=24.0).text(tr("Size"))).changed();
        changed |= ui.add(egui::Slider::new(&mut p.intensity, 0.0..=8.0).text(tr("Intensity"))).changed();
        ui.horizontal(|ui| {
            changed |= crate::color_picker::srgb_color_button(ui, &mut p.color).changed();
            ui.label(tr("Tint"));
        });
        let fits = drift_capacity(p.seconds, p.size);
        if p.count > fits {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} {fits}", tr("At this time and size the swarm holds at most")));
                let r = ui.button(tr("Fit Particles"));
                app.auto.add("dialog.pluginPackage.fitParticles", r.rect, "Fit Particles");
                if r.clicked() {
                    p.count = fits;
                    changed = true;
                }
            });
        }
        return changed;
    }
    if let Settings::Formation(layout) = &mut look.settings {
        ui.label(format!("{} {}", layout.count, tr("editable 3D layers")));
        let mut changed = ui.add(egui::Slider::new(&mut layout.size, 0.005..=0.5).text(tr("Size"))).changed();
        changed |= ui.add(egui::Slider::new(&mut layout.spread, 0.0..=1.0).text(tr("Spread"))).changed();
        changed |= ui.add(egui::Slider::new(&mut layout.depth, 0.0..=1.0).text(tr("Depth"))).changed();
        changed |= ui.add(egui::Slider::new(&mut layout.twist, -720.0..=720.0).text(tr("Twist °"))).changed();
        changed |= ui.add(egui::Slider::new(&mut layout.metallic, 0.0..=1.0).text(tr("Metallic"))).changed();
        changed |= ui.add(egui::Slider::new(&mut layout.roughness, 0.0..=1.0).text(tr("Roughness"))).changed();
        return changed;
    }
    if let Settings::Grade { contrast, saturation, strength } = &mut look.settings {
        let mut changed = ui.add(egui::Slider::new(contrast, 0.0..=2.0).text(tr("Contrast"))).changed();
        changed |= ui.add(egui::Slider::new(saturation, 0.0..=2.0).text(tr("Saturation"))).changed();
        changed |= ui.add(egui::Slider::new(strength, 0.0..=1.0).text(tr("Grade strength"))).changed();
        return changed;
    }
    let Settings::Beacon { search, threshold, radius, intensity, color, streak, angle_degrees, ring } = &mut look.settings else { return false };
    let mut changed = false;
    let mut row = |ui: &mut egui::Ui, id: &str, label: &str, slider: egui::Slider| {
        let r = ui.add(slider.text(tr(label)));
        app.auto.add_response(&format!("dialog.pluginPackage.{id}"), &r, label);
        changed |= r.changed();
    };
    row(ui, "lightX", "Light Position X", egui::Slider::new(&mut look.light[0], 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    row(ui, "lightY", "Light Position Y", egui::Slider::new(&mut look.light[1], 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    row(ui, "searchRadius", "Search Radius", egui::Slider::new(search, 0..=512));
    row(ui, "highlightThreshold", "Highlight Threshold", egui::Slider::new(threshold, 0.0..=16.0).logarithmic(true));
    row(ui, "intensity", "Intensity", egui::Slider::new(intensity, 0.0..=16.0).logarithmic(true));
    row(ui, "size", "Size", egui::Slider::new(radius, 0.5..=512.0).logarithmic(true));
    row(ui, "streak", "Streak", egui::Slider::new(streak, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    row(ui, "streakAngle", "Streak Angle", egui::Slider::new(angle_degrees, -360.0..=360.0).suffix("°"));
    row(ui, "ring", "Ring", egui::Slider::new(ring, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    ui.horizontal(|ui| {
        let r = crate::color_picker::srgb_color_button(ui, color);
        app.auto.add("dialog.pluginPackage.tint", r.rect, "Tint");
        changed |= r.changed();
        ui.label(tr("Tint"));
    });
    let r = ui.checkbox(&mut look.hold, tr("Hold at Light Position When Highlight Is Lost"));
    app.auto.add("dialog.pluginPackage.hold", r.rect, "Hold at Light Position When Highlight Is Lost");
    changed | r.changed()
}

/// The keys Apply writes for a Motion: how many of the 33 samples and how they interpolate.
/// Returns whether either changed.
fn motion_keys(app: &mut EffectcraftApp, ui: &mut egui::Ui, t: &Tokens, look: &mut LayerLook) -> bool {
    let before = look.keys;
    let r = egui::ComboBox::from_label(tr("Keys")).selected_text(tr(look.keys.spacing.label())).show_ui(ui, |ui| {
        for spacing in KeySpacing::ALL {
            ui.selectable_value(&mut look.keys.spacing, spacing, tr(spacing.label()));
        }
    });
    app.auto.add("dialog.pluginPackage.keySpacing", r.response.rect, "Keys");
    let r = egui::ComboBox::from_label(tr("Interpolation")).selected_text(tr(look.keys.ease.label())).show_ui(ui, |ui| {
        for ease in KeyEase::ALL {
            ui.selectable_value(&mut look.keys.ease, ease, tr(ease.label()));
        }
    });
    app.auto.add("dialog.pluginPackage.keyEase", r.response.rect, "Interpolation");
    ui.label(
        egui::RichText::new(tr(
            "Fewer keys follow the samples less closely between keys. The preview shows the keyed result at this frame; a still track stays a single value.",
        ))
        .color(t.text_dim),
    );
    look.keys != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_behavior::dock::Action;
    use effectcraft_engine::Session;
    use serde_json::json;

    fn enabled_beacon() -> (EffectcraftApp, u64) {
        let mut app = EffectcraftApp::new(Session::default());
        app.set_workspace("Default");
        app.session.execute("comp.new", json!({"name":"Main","width":64,"height":64,"duration":1,"frameRate":30})).unwrap();
        let id = app.session.execute("layer.newSolid", json!({"width":64,"height":64,"color":"#808080"})).unwrap()["layer"].as_u64().unwrap();
        app.session.state.selected_layers = vec![LayerId(id)];
        app.session.plugin_review_import_bundled_beacon().unwrap();
        open(&mut app);
        enable(&mut app);
        (app, id)
    }

    fn shown_beacon(app: &mut EffectcraftApp, ctx: &egui::Context) {
        let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
        let frame = app.session.plugin_layer_job(&on.grant, &on.look, 32).unwrap()(Default::default()).unwrap();
        let Shot { pixels, frame } = Shot::of(frame, [0.0; 3]);
        on.preview = Some(view::Shown {
            texture: ctx.load_texture("beacon", pixels, egui::TextureOptions::LINEAR),
            report: frame.report,
            gpu_report: frame.gpu_report,
            comp: frame.comp,
            key: on.look.preview_frame,
            frame: frame.frame,
            light: frame.light,
        });
        on.submitted = Some(on.look.clone());
        on.dirty = false;
        assert!(on.ready());
    }

    #[test]
    fn numeric_edit_scope_follows_a_grant_across_layouts_and_expires_on_close() {
        let (mut app, _) = enabled_beacon();
        let ctx = egui::Context::default();
        let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
        on.look.light = [0.25, 0.75];
        shown_beacon(&mut app, &ctx);
        let draw = |app: &mut EffectcraftApp, width: f32| {
            app.auto.begin_frame();
            ctx.run_ui(Default::default(), |ui| {
                let bounds = egui::Rect::from_min_size(ui.min_rect().min, vec2(width, 720.));
                panel(app, ui, bounds);
            })
            .textures_delta
            .clear();
            app.auto.elements.iter().find(|e| e.id == "dialog.pluginPackage.lightX").unwrap().response_id.unwrap()
        };
        let field = draw(&mut app, 480.);
        app.apply_dock(Action::float(WORKSPACE, crate::dock_command::rect_of([50., 60., 960., 720.]))).unwrap();
        assert_eq!(draw(&mut app, 960.), field);
        app.apply_dock(Action::move_beside(WORKSPACE, crate::dock::PanelKind::Composition, craft_behavior::dock::DockPlacement::tab(None))).unwrap();
        open(&mut app);
        assert_eq!(draw(&mut app, 320.), field);
        assert!(matches!(&app.plugin_package, Some(Flow::Enabled(on)) if on.look.light == [0.25, 0.75] && on.ready()));
        dispatch(&mut app, Some(Act::Reset));
        shown_beacon(&mut app, &ctx);
        assert_eq!(draw(&mut app, 960.), field);
        assert!(matches!(&app.plugin_package, Some(Flow::Enabled(on)) if on.look == LayerLook::from_grant(&on.offer, &on.grant)));
        app.close_panel(WORKSPACE);
        open(&mut app);
        enable(&mut app);
        shown_beacon(&mut app, &ctx);
        assert_ne!(draw(&mut app, 480.), field);
    }

    #[test]
    fn changed_toggles_hide_old_pixels_and_only_the_new_draft_applies_in_one_step() {
        let (mut app, _) = enabled_beacon();
        let ctx = egui::Context::default();
        let steps = app.session.history.undo.len();
        shown_beacon(&mut app, &ctx);
        let Some(Flow::Enabled(mut on)) = app.plugin_package.take() else { panic!() };
        // An edit is still detected when the widget did not signal a change.
        on.look.hold = !on.look.hold;
        assert!(!on.ready());
        let tokens = app.tokens;
        ctx.run_ui(Default::default(), |ui| preview(&mut app, ui, &tokens, &mut on)).textures_delta.clear();
        assert!(!app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.preview"));
        on.reconcile();
        assert!(on.dirty);
        app.plugin_package = Some(Flow::Enabled(on));
        dispatch(&mut app, Some(Act::Apply));
        assert_eq!(app.session.history.undo.len(), steps);
        shown_beacon(&mut app, &ctx);
        dispatch(&mut app, Some(Act::Apply));
        assert!(app.plugin_package.is_none());
        assert_eq!(app.session.history.undo.len(), steps + 1);
        assert!(app.session.undo());
        assert_eq!(app.session.history.undo.len(), steps);
    }

    #[test]
    fn reset_retires_a_pending_frame_even_when_its_values_match_the_defaults() {
        let (mut app, _) = enabled_beacon();
        let ctx = egui::Context::default();
        shown_beacon(&mut app, &ctx);
        let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
        let task = PreviewTask::start_interruptible(|_| Err("retired result".into()), || {}).unwrap();
        on.pending = Some(Job { task, superseded: false, key: None, original: false });
        assert!(!on.current_frame());
        dispatch(&mut app, Some(Act::Reset));
        let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
        assert!(on.pending.as_ref().is_some_and(|job| job.superseded));
        assert!(on.preview.is_none() && on.dirty && !on.ready());
    }

    #[test]
    fn capture_hides_an_already_drawn_preview_without_restarting_or_retiring_it() {
        let (mut app, _) = enabled_beacon();
        let ctx = egui::Context::default();
        shown_beacon(&mut app, &ctx);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(960., 720.));
        let draw = |app: &mut EffectcraftApp| {
            app.auto.begin_frame();
            ctx.run_ui(Default::default(), |ui| panel(app, ui, bounds)).textures_delta.clear();
        };
        draw(&mut app);
        assert!(app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.lightX"));
        let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
        let scope = on.scope;
        let texture = on.preview.as_ref().unwrap().texture.id();
        app.draw_geom = Some(crate::DrawGeometry { rect: bounds, ppp: 1., epoch: 0 });
        let (tx, _rx) = std::sync::mpsc::channel();
        app.admit_screenshot(&ctx, None, crate::ShotTarget::Window, tx);
        draw(&mut app);
        assert!(app.auto.previous.iter().any(|e| e.id == "dialog.pluginPackage.lightX"));
        assert!(app.auto.query("dialog.pluginPackage.").is_empty());
        assert!(!app.auto.elements.iter().any(|e| e.private_package()));
        let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
        assert_eq!(on.scope, scope);
        assert_eq!(on.preview.as_ref().unwrap().texture.id(), texture);
        assert!(on.ready() && on.pending.is_none());
    }

    #[test]
    fn automated_passes_neither_expose_numeric_controls_nor_start_private_renders() {
        for synthetic in [true, false] {
            let (mut app, _) = enabled_beacon();
            app.synthetic_in_flight = synthetic;
            app.agent_in_flight = !synthetic;
            let ctx = egui::Context::default();
            let draw = |app: &mut EffectcraftApp| {
                ctx.run_ui(Default::default(), |ui| {
                    let bounds = ui.max_rect();
                    panel(app, ui, bounds);
                })
                .textures_delta
                .clear();
            };
            draw(&mut app);
            assert!(!app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.lightX"));
            assert!(matches!(&app.plugin_package, Some(Flow::Enabled(on)) if on.dirty && on.pending.is_none()));
            // Even while hidden, a selection change must retire the grant.
            app.session.state.selected_layers.clear();
            draw(&mut app);
            assert!(matches!(app.plugin_package, Some(Flow::Stale(_))));
            assert!(!app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.enable"));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod presets {
        use super::*;

        fn request(app: &mut EffectcraftApp, saving: bool) -> PresetPicker {
            let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
            // Exercise the picker with a real layer grant and a stand-in RGB binding.
            if on.look.custom.is_empty() {
                on.look.custom.extend([0.2, 0.3, 0.4]);
            }
            on.preset_files.request(saving, &on.offer.status, &on.offer.controls, &on.look.custom).unwrap()
        }

        #[test]
        fn native_answers_only_start_review_and_reset_discards_it() {
            for saving in [false, true] {
                let (mut app, _) = enabled_beacon();
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("settings.json");
                if !saving {
                    std::fs::write(&path, "invalid until read").unwrap();
                }
                let reply = path.display().to_string();
                app.hooks.file_dialog_async = Some(Box::new(move |dialog, done| {
                    if saving {
                        assert_eq!(dialog, FileDialog::Save { default: "preset.json".into(), ext: "json".into(), project: false });
                    } else {
                        assert_eq!(dialog, FileDialog::Open { exts: vec!["json".into()], many: false });
                    }
                    done(Ok(vec![reply.clone()]));
                }));
                let picker = request(&mut app, saving);
                let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
                let draft = on.look.custom.clone();
                dispatch(&mut app, Some(Act::ChoosePreset(picker)));
                app.run_dialog_answers();
                let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
                assert_eq!(on.look.custom, draft);
                assert_eq!(on.preset_files.display(&on.offer.status, &draft).1, Some(path.as_path()));
                dispatch(&mut app, Some(Act::Reset));
                assert!(matches!(&app.plugin_package, Some(Flow::Enabled(on)) if !on.preset_files.pending()));
                assert_eq!(path.exists(), !saving);
            }
        }

        #[test]
        fn automation_cannot_open_a_picker_and_cancel_only_retires_the_preset() {
            let (mut app, _) = enabled_beacon();
            let picker = request(&mut app, true);
            app.hooks.file_dialog_async = Some(Box::new(|_, done| done(Err("late failure".into()))));
            for synthetic in [true, false] {
                app.synthetic_in_flight = synthetic;
                app.agent_in_flight = !synthetic;
                dispatch(&mut app, Some(Act::ChoosePreset(picker.clone())));
                assert!(!app.file_dialogs.any());
            }
            app.agent_in_flight = false;
            dispatch(&mut app, Some(Act::ChoosePreset(picker.clone())));
            assert!(app.file_dialogs.any());
            dispatch(&mut app, Some(Act::Cancel));
            assert!(!picker.live());
            app.run_dialog_answers();
            let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
            app.session.plugin_layer_check(&on.grant).unwrap();
            assert!(!on.preset_files.pending());
            assert!(on.preset_files.message().is_none());

            let next = request(&mut app, false);
            dispatch(&mut app, Some(Act::ChoosePreset(next.clone())));
            app.session.execute("file.closeProject", json!({})).unwrap();
            app.session.plugin_review_import_bundled_beacon().unwrap();
            app.run_dialog_answers();
            assert!(!next.live());
            assert!(app.dialog.is_none() && app.plugin_package.is_none());
            assert!(app.session.plugin_review_status().is_some());
        }

        #[test]
        fn closing_the_workspace_revokes_the_picker_even_if_reopened_before_the_answer() {
            for paused in [false, true] {
                let (mut app, _) = enabled_beacon();
                app.hooks.file_dialog_async = Some(Box::new(|_, done| done(Ok(vec!["late.json".into()]))));
                let picker = request(&mut app, true);
                dispatch(&mut app, Some(Act::ChoosePreset(picker.clone())));
                if paused {
                    assert!(crate::panels::unsaved::guard(&mut app, "file.closeProject", &json!({})));
                    assert!(app.dialog_state.unsaved.resume_plugin);
                }
                app.close_panel(WORKSPACE);
                assert!(!picker.live());
                assert!(!app.dialog_state.unsaved.resume_plugin);
                app.show_panel(WORKSPACE);
                if paused {
                    assert_eq!(app.dialog, Some(Dialog::UnsavedChanges));
                    assert!(app.dialog_state.unsaved.command.is_some());
                    crate::panels::unsaved::cancel(&mut app, &egui::Context::default());
                }
                app.run_dialog_answers();
                assert!(app.plugin_package.is_none() && app.dialog.is_none());
            }
        }

        #[test]
        fn retry_keeps_ownership_but_rejects_the_old_answer_and_changed_selection() {
            let (mut app, _) = enabled_beacon();
            app.hooks.file_dialog_async = Some(Box::new(|_, _| {}));
            let picker = request(&mut app, false);
            dispatch(&mut app, Some(Act::ChoosePreset(picker.clone())));
            let serial = |app: &EffectcraftApp| match &app.plugin_package {
                Some(Flow::Picking(id, Picker::Preset(..))) => *id,
                _ => panic!(),
            };
            let first = serial(&app);
            dispatch(&mut app, Some(Act::RetryPreset));
            assert_eq!(serial(&app), first);
            assert!(app.file_dialogs.up(false, 0.0));
            assert!(!app.file_dialogs.up(true, 0.1));
            dispatch(&mut app, Some(Act::RetryPreset));
            let second = serial(&app);
            assert_ne!(first, second);
            answered(&mut app, Some(first), Err("expired".into()));
            assert_eq!(serial(&app), second);
            assert!(picker.live());
            app.session.state.selected_layers.clear();
            answered(&mut app, Some(second), Ok(vec!["stale.json".into()]));
            assert!(!picker.live());
            assert!(matches!(app.plugin_package, Some(Flow::Stale(_))));
        }
    }

    #[test]
    fn automated_or_closed_dialog_cannot_confirm_marker_removal() {
        for synthetic in [false, true] {
            let mut app = EffectcraftApp::new(Session::default());
            app.dialog = Some(Dialog::PluginPackage);
            app.synthetic_in_flight = synthetic;
            app.agent_in_flight = !synthetic;
            app.plugin_package = Some(Flow::Cleanup(Box::new(cleanup::Dialog::new("Private".into(), Err("Private error".into())))));
            let tokens = app.tokens;
            let ctx = egui::Context::default();
            ctx.run_ui(Default::default(), |_| show(&mut app, &ctx, &tokens)).textures_delta.clear();
            assert!(!app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.choose"));
            dispatch(&mut app, Some(Act::ConfirmRemoval));
            assert!(matches!(app.plugin_package, Some(Flow::Cleanup(_))));
            app.synthetic_in_flight = false;
            app.agent_in_flight = false;
            app.dialog = None;
            dispatch(&mut app, Some(Act::ConfirmRemoval));
            sync(&mut app);
            assert!(app.plugin_package.is_none());
        }
    }

    #[test]
    fn automation_never_draws_private_inspection_controls() {
        for synthetic in [false, true] {
            let mut app = EffectcraftApp::new(Session::default());
            app.synthetic_in_flight = synthetic;
            app.agent_in_flight = !synthetic;
            app.plugin_package = Some(Flow::Inspection(Box::new(inspection::Dialog::new("Private".into(), Err("Private error".into())))));
            let tokens = app.tokens;
            let ctx = egui::Context::default();
            ctx.run_ui(Default::default(), |_| show(&mut app, &ctx, &tokens)).textures_delta.clear();
            assert!(!app.auto.elements.iter().any(|e| e.id == "dialog.pluginPackage.review"));
            assert!(matches!(app.plugin_package, Some(Flow::Inspection(_))));
        }
    }

    #[test]
    fn browse_opens_the_workspace_and_only_the_current_folder_answer_starts_discovery() {
        let mut app = EffectcraftApp::new(Session::default());
        app.set_workspace("Default");
        app.session.plugin_review_import_bundled_beacon().unwrap();
        open(&mut app);
        dispatch(&mut app, Some(Act::Browse));
        assert!(crate::menus::panel_shown(&app, WORKSPACE));
        assert!(app.dialog.is_none());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().display().to_string();
        app.hooks.file_dialog_async = Some(Box::new(move |dialog, done| {
            assert_eq!(dialog, FileDialog::Folder);
            done(Ok(vec![path.clone()]));
        }));
        library_action(&mut app, library::Action::ChooseFolder);
        dispatch(&mut app, Some(Act::Cancel));
        app.run_dialog_answers();
        assert!(app.plugin_library.folder().is_none());
        library_action(&mut app, library::Action::ChooseFolder);
        app.run_dialog_answers();
        assert_eq!(app.plugin_library.folder(), Some(dir.path()));
        assert!(app.dialog.is_none());
        assert!(!app.session.plugin_review_status().unwrap().enabled);
    }

    #[test]
    fn track_file_choosers_require_desktop_input_and_discard_late_answers() {
        for export in [false, true] {
            let mut app = EffectcraftApp::new(Session::default());
            app.dialog = Some(Dialog::PluginPackage);
            app.plugin_package = Some(Flow::Track(Box::new(track::Dialog::new("Track".into(), Err("No package".into()), Err("No package".into())))));
            app.hooks.file_dialog_async = Some(Box::new(move |dialog, done| {
                if export {
                    assert_eq!(dialog, FileDialog::Save { default: "Track.json".into(), ext: "json".into(), project: false });
                } else {
                    assert_eq!(dialog, FileDialog::Open { exts: vec!["json".into()], many: false });
                }
                done(Ok(vec!["late.json".into()]));
            }));
            app.synthetic_in_flight = true;
            dispatch(&mut app, Some(Act::ChooseTrack(export)));
            assert!(matches!(app.plugin_package, Some(Flow::Track(_))));
            app.synthetic_in_flight = false;
            dispatch(&mut app, Some(Act::ChooseTrack(export)));
            assert!(matches!(app.plugin_package,Some(Flow::Picking(_,Picker::Track(_,mode))) if mode == export));
            dispatch(&mut app, Some(Act::Cancel));
            app.run_dialog_answers();
            assert!(app.plugin_package.is_none() && app.dialog.is_none());
        }
    }

    #[test]
    fn picture_chooser_requires_desktop_input_and_ignores_answers_after_cancel() {
        let mut app = EffectcraftApp::new(Session::default());
        app.dialog = Some(Dialog::PluginPackage);
        app.plugin_package = Some(Flow::Scene(Box::new(scene::Dialog::new("Still".into(), Err("No package".into())))));
        app.hooks.file_dialog_async = Some(Box::new(|dialog, done| {
            assert_eq!(dialog, FileDialog::Save { default: "ProofFrame.qoi".into(), ext: "qoi".into(), project: false });
            done(Ok(vec!["late.qoi".into()]));
        }));
        app.synthetic_in_flight = true;
        dispatch(&mut app, Some(Act::ChoosePicture));
        assert!(matches!(app.plugin_package, Some(Flow::Scene(_))));
        app.synthetic_in_flight = false;
        dispatch(&mut app, Some(Act::ChoosePicture));
        assert!(matches!(app.plugin_package, Some(Flow::Picking(_, Picker::Picture(_)))));
        dispatch(&mut app, Some(Act::Cancel));
        app.run_dialog_answers();
        assert!(app.plugin_package.is_none() && app.dialog.is_none());
    }

    #[test]
    fn formation_mesh_picker_keeps_review_off_and_discards_late_answers() {
        let mut app = EffectcraftApp::new(Session::default());
        app.session.execute("comp.new", json!({"name":"Main","width":64,"height":64,"duration":1,"frameRate":30})).unwrap();
        app.session.execute("comp.renderer", json!({"renderer":"advanced3d"})).unwrap();
        let id = app.session.execute("layer.newSolid", json!({"width":64,"height":64,"color":"#808080"})).unwrap()["layer"].as_u64().unwrap();
        app.session.state.selected_layers = vec![LayerId(id)];
        open(&mut app);
        dispatch(&mut app, Some(Act::Formation));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("triangle.obj");
        std::fs::write(&file, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        app.hooks.file_dialog_async = Some(Box::new(move |dialog, done| {
            assert_eq!(dialog, FileDialog::Open { exts: vec!["obj".into()], many: false });
            done(Ok(vec![file.display().to_string()]));
        }));
        dispatch(&mut app, Some(Act::ChooseMesh));
        app.run_dialog_answers();
        assert!(matches!(&app.plugin_package, Some(Flow::Offered {offer,error:None,..}) if offer.mesh_counts()==Some((3,1))));
        app.hooks.file_dialog_async = Some(Box::new(|_, done| done(Ok(vec![]))));
        dispatch(&mut app, Some(Act::ChooseMesh));
        app.run_dialog_answers();
        assert!(matches!(&app.plugin_package, Some(Flow::Offered {offer,..}) if offer.mesh_counts()==Some((3,1))));
        dispatch(&mut app, Some(Act::ChooseMesh));
        dispatch(&mut app, Some(Act::Cancel));
        app.run_dialog_answers();
        assert!(app.plugin_package.is_none());
        assert!(!app.session.plugin_review_status().unwrap().enabled);
    }

    #[test]
    fn opening_the_package_resumes_controls_and_cancel_revokes_queued_work() {
        let (mut app, _) = enabled_beacon();
        let Some(Flow::Enabled(on)) = &mut app.plugin_package else { panic!() };
        on.look.light = [0.25, 0.75];
        let queued = app.session.plugin_layer_job(&on.grant, &on.look, 32).unwrap();
        app.show_panel(crate::dock::PanelKind::EffectsPresets);
        open(&mut app);
        assert!(crate::menus::panel_shown(&app, WORKSPACE));
        assert!(matches!(&app.plugin_package, Some(Flow::Enabled(on)) if on.look.light == [0.25, 0.75]));
        dispatch(&mut app, Some(Act::Cancel));
        assert!(queued(Default::default()).is_err());
        open(&mut app);
        assert!(matches!(app.plugin_package, Some(Flow::Offered { camera: false, .. })));
    }

    #[test]
    fn a_late_picker_cannot_replace_the_next_projects_review() {
        let mut app = EffectcraftApp::new(Session::default());
        open(&mut app);
        app.hooks.file_dialog_async = Some(Box::new(|_, done| done(Ok(vec!["missing.craftplugin".into()]))));
        choose(&mut app, Picker::Package);
        app.session.execute("file.closeProject", json!({})).unwrap();
        app.session.plugin_review_import_bundled_beacon().unwrap();
        app.run_dialog_answers();
        assert!(app.dialog.is_none() && app.plugin_package.is_none());
        assert!(app.session.plugin_review_status().is_some());
    }

    #[test]
    fn cancelling_a_close_resumes_the_same_modal_offer() {
        let (mut app, _) = enabled_beacon();
        dispatch(&mut app, Some(Act::Cancel));
        app.session.execute("comp.renderer", json!({"renderer":"advanced3d"})).unwrap();
        open(&mut app);
        dispatch(&mut app, Some(Act::Formation));
        let Some(Flow::Offered { offer, .. }) = &mut app.plugin_package else { panic!() };
        offer.choose_mesh(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        assert!(crate::panels::unsaved::guard(&mut app, "file.closeProject", &json!({})));
        sync(&mut app);
        crate::panels::unsaved::cancel(&mut app, &egui::Context::default());
        assert_eq!(app.dialog, Some(Dialog::PluginPackage));
        assert!(matches!(&app.plugin_package, Some(Flow::Offered { offer, .. }) if offer.mesh_counts() == Some((3, 1))));
        assert!(app.session.plugin_review_status().is_some());
    }

    #[test]
    fn exit_and_host_drop_retire_queued_layer_work() {
        for explicit in [true, false] {
            let (mut app, _) = enabled_beacon();
            let Some(Flow::Enabled(on)) = &app.plugin_package else { panic!() };
            let queued = app.session.plugin_layer_job(&on.grant, &on.look, 32).unwrap();
            if explicit {
                app.shutdown_plugins();
                assert!(app.plugin_package.is_none() && app.session.plugin_review_status().is_none());
            } else {
                drop(app);
            }
            assert!(queued(Default::default()).is_err());
        }
    }

    #[test]
    fn workspace_tabs_keep_consent_but_reselection_and_closing_end_it() {
        let (mut app, id) = enabled_beacon();
        assert!(app.dialog.is_none());
        assert!(crate::menus::panel_shown(&app, WORKSPACE));
        app.show_panel(crate::dock::PanelKind::EffectsPresets);
        assert!(!crate::menus::panel_shown(&app, WORKSPACE));
        sync(&mut app);
        assert!(matches!(app.plugin_package, Some(Flow::Enabled(_))));
        app.session.state.selected_layers.clear();
        sync(&mut app);
        assert!(matches!(app.plugin_package, Some(Flow::Stale(_))));
        app.session.state.selected_layers = vec![LayerId(id)];
        open(&mut app);
        enable(&mut app);
        app.apply_dock(Action::float(WORKSPACE, crate::dock_command::rect_of([50.0, 60.0, 720.0, 480.0]))).unwrap();
        assert!(matches!(app.plugin_package, Some(Flow::Enabled(_))));
        app.close_panel(WORKSPACE);
        app.show_panel(WORKSPACE);
        assert!(app.ui.dock.is_open(WORKSPACE));
        assert!(app.plugin_package.is_none());
    }
}
