// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = gnd_lib::elevated_main() {
        std::process::exit(code);
    }
    gnd_lib::run()
}
