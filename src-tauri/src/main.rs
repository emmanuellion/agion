#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // sandboxrs-windows probes AppContainer by relaunching this executable with
    // SANDBOXRS_PROBE_SELF and expects an immediate exit 0, not a second app.
    if std::env::var_os("SANDBOXRS_PROBE_SELF").is_some() {
        return;
    }
    agion_lib::run()
}
