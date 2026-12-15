//! Retired Startup and Shutdown folders, and who may open ScriptUI panels. Scripts in the user's
//! `Scripts/Startup` and `Scripts/Shutdown` folders no longer run by themselves: third-party code
//! that runs at launch is the Craft plugin kit's job. Their files stay untouched.

use std::sync::Arc;

use effectcraft_engine::Session;
use effectcraft_engine::commands::scripts::{OPEN_PANELS_FILE, SCRIPTS_DIR};
use effectcraft_engine::config::{ConfigStore, MemoryConfig};
use effectcraft_engine::scriptui::WindowKind;
use serde_json::json;

fn session(store: &Arc<MemoryConfig>) -> Session {
    let mut s = Session::default();
    crate::install(&mut s);
    s.config = Some(store.clone());
    s
}

/// A script that records that it ran in the `Startup Test` / `order` script setting.
const MARK: &str = r#"app.settings.saveSetting("Startup Test", "order", "ran");"#;

fn ran(s: &mut Session) -> bool {
    s.execute("script.settings.get", json!({"section": "Startup Test", "key": "order"})).unwrap()["have"] == true
}

#[test]
fn startup_and_shutdown_folders_no_longer_run() {
    let store = Arc::new(MemoryConfig::default());
    let files = [format!("{SCRIPTS_DIR}/Startup/A.jsx"), format!("{SCRIPTS_DIR}/Shutdown/Quit.jsx")];
    for f in &files {
        store.write(f, MARK).unwrap();
    }
    let mut s = session(&store);
    for id in ["file.runStartupScripts", "file.runShutdownScripts"] {
        assert!(s.execute(id, json!({})).is_err(), "{id} still runs");
    }
    // What the apps still run at launch opens no folder script.
    s.execute("window.restoreScriptPanels", json!({})).unwrap();
    assert!(!ran(&mut s));
    // Nor are they offered as File ▸ Scripts submenus.
    let list = s.execute("file.scripts.list", json!({})).unwrap();
    assert!(!list.as_array().unwrap().iter().any(|e| e["source"] == "installed"), "{list}");
    for f in &files {
        assert_eq!(store.read(f).as_deref(), Some(MARK), "{f}: the file stays");
    }
}

const PANEL: &str = "Layer Tools.jsx";

/// A session where the bundled Layer Tools panel was open at the last quit.
fn session_with_panel(store: &Arc<MemoryConfig>) -> Session {
    store.write(OPEN_PANELS_FILE, &json!({"open": [PANEL]}).to_string()).unwrap();
    session(store)
}

fn panel_open(s: &Session) -> bool {
    s.script_ui.windows.iter().any(|w| w.kind == WindowKind::Panel && w.script == PANEL)
}

/// The commands that open ScriptUI panels, which run the panel's script.
fn panel_commands() -> [(&'static str, serde_json::Value); 2] {
    [("window.scriptPanel", json!({"name": PANEL})), ("window.restoreScriptPanels", json!({}))]
}

#[test]
fn scripts_cannot_open_script_panels() {
    for (id, params) in panel_commands() {
        let store = Arc::new(MemoryConfig::default());
        let mut s = session_with_panel(&store);
        let r = s.execute("script.run", json!({"code": format!("app.run('{id}', {params})")})).unwrap();
        assert!(r["error"]["message"].as_str().is_some_and(|m| m.contains("scripts can't run scripts")), "{id}: {r}");
        assert!(!panel_open(&s), "{id}");
        assert_eq!(store.read(OPEN_PANELS_FILE).unwrap_or_default(), json!({"open": [PANEL]}).to_string(), "{id}");
    }
}

#[test]
fn command_scripts_and_batches_cannot_open_script_panels() {
    for (id, params) in panel_commands() {
        let store = Arc::new(MemoryConfig::default());
        let mut s = session_with_panel(&store);
        let e = s.execute("file.runScript", json!({"steps": [{"command": id, "params": params}]})).unwrap_err().to_string();
        assert!(e.contains("scripts can't run scripts"), "{id}: {e}");
        let e = s.execute("engine.batch", json!({"steps": [{"command": id, "params": params}]})).unwrap_err().to_string();
        assert!(e.contains("can't run inside a batch"), "{id}: {e}");
        assert!(!panel_open(&s), "{id}");
    }
}

#[test]
fn the_app_still_reopens_script_panels_at_launch() {
    let store = Arc::new(MemoryConfig::default());
    let mut s = session_with_panel(&store);
    // As the desktop and web apps call it at launch.
    let r = s.execute("window.restoreScriptPanels", json!({})).unwrap();
    assert_eq!(r, json!({"opened": [PANEL], "failed": []}));
    assert!(panel_open(&s));
}
