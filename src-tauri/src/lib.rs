
mod database;

use std::sync::Mutex;
use tauri::Manager;


#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())

        .setup(|app| {
            // 1. Get IDEA's application data directory.
            let app_data_dir = app.path().app_data_dir()?;

            // 2. Define the database location.
            let db_path = app_data_dir.join("idea.db");

            // 3. Initialize the database.
            let connection = database::init_db(&db_path)
                .map_err(|error| {
                    std::io::Error::other(error.to_string())
                })?;

            // 4. Store the connection in Tauri state.
            app.manage(Mutex::new(connection));

            println!("IDEA database initialized: {:?}", db_path);

            Ok(())
        })

        .invoke_handler(tauri::generate_handler![greet])

        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

