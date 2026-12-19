#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // S3 must run before the first web view exists.
    gooseplayer_lib::guard_debug_port();
    // H3: every proof hook goes through one dispatcher. A protected run ends
    // there with code 3, before the hook runs or writes anything.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = gooseplayer_lib::run_hook(&args) {
        std::process::exit(code);
    }
    // A second player window is its own process: it must not hand itself
    // back to the first instance.
    let single_instance = std::env::var_os("GOOSEPLAYER_NEW_WINDOW").is_none();
    gooseplayer_lib::run(single_instance);
}
