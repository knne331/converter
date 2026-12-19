#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod commands;
mod convert;
mod data;
mod error;
mod ffmpeg;
mod files;
mod formats;
mod imaging;
mod media;
mod names;
mod pdf;
mod subtitle;
mod text;
mod types;
mod video;
mod xml;
mod zip;

use tauri::{Manager, RunEvent};

fn main() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|_app| {
            convert::reset_temp_root();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::select_files,
            commands::describe_paths,
            commands::get_thumbnail,
            commands::convert_file,
            commands::cancel_conversion,
            commands::choose_folder,
            commands::save_output,
            commands::save_outputs,
            commands::save_outputs_to_folder,
            commands::show_in_folder,
            commands::open_folder
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("Converter konnte nicht gestartet werden.");

    app.run(|_app_handle, event| {
        if let RunEvent::Exit = event {
            media::cancel_jobs();
            convert::cleanup_temp_root();
        }
    });
}
