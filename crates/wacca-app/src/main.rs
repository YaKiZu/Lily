//! The `lily` executable; the game is the `wacca_app` library (shared with the iOS app).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    wacca_app::main()
}
