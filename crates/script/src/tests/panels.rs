//! ScriptUI panels: the bundled panels are listed at the bottom of the Window menu, open as
//! dockable panels with `this` = the panel, and the panels open when the app quits open again at
//! the next launch. The user's `Scripts/ScriptUI Panels` folder is a retired extension path:
//! scripts there are neither listed nor run, and their files stay untouched.

use std::sync::Arc;

use effectcraft_engine::Session;
use effectcraft_engine::commands::scripts::{OPEN_PANELS_FILE, PANELS_DIR};
use effectcraft_engine::config::{ConfigStore, MemoryConfig};
use effectcraft_engine::scriptui::WindowKind;
use serde_json::json;

const PANEL: &str = "var p = this;\np.add('statictext', undefined, 'Hello from a panel');\np.layout.layout(true);\n";

fn session(store: &Arc<MemoryConfig>) -> Session {
    let mut s = Session::default();
    crate::install(&mut s);
    s.config = Some(store.clone());
    s
}

fn panel_window(s: &Session, name: &str) -> Option<u32> {
    s.script_ui.windows.iter().find(|w| w.kind == WindowKind::Panel && w.script == name).map(|w| w.id)
}

fn remembered(store: &MemoryConfig) -> serde_json::Value {
    serde_json::from_str(&store.read(OPEN_PANELS_FILE).unwrap_or_default()).unwrap_or_default()
}

#[test]
fn a_panel_dropped_in_the_retired_folder_stays_inert() {
    let store = Arc::new(MemoryConfig::default());
    for name in ["Hello Panel.jsx", "Motion Kit/Animate.jsx"] {
        store.write(&format!("{PANELS_DIR}/{name}"), PANEL).unwrap();
    }
    let mut s = session(&store);
    let cx = effectcraft_engine::menus::DynCtx::default();
    let (entries, _) = effectcraft_engine::menus::dynamic(&s, "scriptPanels", &cx);
    let names: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
    assert!(names.contains(&"Layer Tools.jsx"), "the bundled panels stay: {names:?}");
    let list = s.execute("file.scripts.list", json!({})).unwrap();
    for name in ["Hello Panel.jsx", "Motion Kit/Animate.jsx"] {
        assert!(!names.iter().any(|n| n.ends_with(name.rsplit('/').next().unwrap_or(name))), "{name} listed: {names:?}");
        assert!(!list.as_array().unwrap().iter().any(|e| e["name"] == name), "{name}: {list}");
        assert!(s.execute("window.scriptPanel", json!({"name": name})).is_err(), "{name} opened");
        assert!(panel_window(&s, name).is_none());
        assert_eq!(store.read(&format!("{PANELS_DIR}/{name}")).as_deref(), Some(PANEL), "{name}: the file stays");
    }
    assert!(s.drain_events().iter().all(|e| !matches!(e, effectcraft_engine::Event::Frontend { command, .. } if command == "window.scriptPanel")));
}

#[test]
fn open_bundled_panels_open_again_at_the_next_launch() {
    let store = Arc::new(MemoryConfig::default());
    let mut s = session(&store);
    let r = s.execute("window.scriptPanel", json!({"name": "Layer Tools.jsx"})).unwrap();
    let id = r["window"].as_u64().unwrap() as u32;
    let w = s.script_ui.window(id).unwrap();
    assert_eq!((w.kind, w.title.as_str()), (WindowKind::Panel, "Layer Tools"));
    // Frontends dock it (`window.scriptPanel {window}` for the UI).
    let events = s.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, effectcraft_engine::Event::Frontend { command, params } if command == "window.scriptPanel" && params["window"] == id))
    );
    assert_eq!(remembered(&store), json!({"open": ["Layer Tools.jsx"]}));
    // Quit with it open; the next launch opens it again.
    drop(s);
    let mut s = session(&store);
    let r = s.execute("window.restoreScriptPanels", json!({})).unwrap();
    assert_eq!(r, json!({"opened": ["Layer Tools.jsx"], "failed": []}));
    // Closing a panel (its tab) forgets it.
    let id = panel_window(&s, "Layer Tools.jsx").unwrap();
    s.execute("scriptui.close", json!({"window": id})).unwrap();
    assert_eq!(remembered(&store), json!({"open": []}));
    // A remembered panel from the retired folder is reported and forgotten, its file kept; the
    // bundled one opens.
    store.write(&format!("{PANELS_DIR}/Hello Panel.jsx"), PANEL).unwrap();
    store.write(OPEN_PANELS_FILE, &json!({"open": ["Gone.jsx", "Hello Panel.jsx", "Layer Tools.jsx"]}).to_string()).unwrap();
    let mut s = session(&store);
    let r = s.execute("window.restoreScriptPanels", json!({})).unwrap();
    assert_eq!(r["opened"], json!(["Layer Tools.jsx"]));
    let failed: Vec<&str> = r["failed"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(failed, ["Gone.jsx", "Hello Panel.jsx"]);
    assert_eq!(remembered(&store), json!({"open": ["Layer Tools.jsx"]}));
    assert_eq!(store.read(&format!("{PANELS_DIR}/Hello Panel.jsx")).as_deref(), Some(PANEL));
    // A corrupt list opens nothing (and is no error).
    store.write(OPEN_PANELS_FILE, "{not json").unwrap();
    let mut s = session(&store);
    assert_eq!(s.execute("window.restoreScriptPanels", json!({})).unwrap(), json!({"opened": [], "failed": []}));
}
