//! The video helper protocol end to end against a stand-in helper. This binary is both sides:
//! started with `--effectcraft-helper` it is the helper, otherwise it runs the checks, starting
//! itself as the helper. (`harness = false`: libtest would reject the helper argument.)

mod video;

use effectcraft_helper_host::protocol::HELPER_ARG;

fn check(name: &str, ok: bool, detail: impl std::fmt::Debug) -> bool {
    println!("{} {name}{}", if ok { "ok  " } else { "FAIL" }, if ok { String::new() } else { format!(": {detail:?}") });
    ok
}

fn run_checks() -> bool {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return check("current exe", false, e),
    };
    let state = std::env::temp_dir().join(format!("ec-fake-helper-state-{}", std::process::id()));
    effectcraft_helper_host::blocklist::set_state_dir(state.clone());
    let all = video::run_checks(&exe);
    let _ = std::fs::remove_dir_all(&state);
    all
}

/// The one test this binary reports to test runners.
const TEST_NAME: &str = "helper_protocol";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == HELPER_ARG) {
        if !video::is_fake() {
            eprintln!("fake helper: only the video stand-in is left");
            std::process::exit(1);
        }
        if let Err(e) = video::serve_fake() {
            eprintln!("fake video helper: {e}");
            std::process::exit(1);
        }
        return;
    }
    // The libtest listing protocol cargo-nextest uses (`--list --format terse`, with and without
    // `--ignored`): one `name: test` line, then nextest runs `<binary> helper_protocol --exact`.
    if args.iter().any(|a| a == "--list") {
        if !args.iter().any(|a| a == "--ignored") {
            println!("{TEST_NAME}: test");
        }
        return;
    }
    if !run_checks() {
        std::process::exit(1);
    }
}
