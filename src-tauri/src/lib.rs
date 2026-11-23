
mod database;

use serde::Serialize;
use std::sync::Mutex;
use tauri::Manager;
use tauri::State;

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command]
fn get_database_tables(
    db: State<'_, Mutex<rusqlite::Connection>>,
) -> Result<Vec<String>, String> {
    let connection = db
        .lock()
        .map_err(|error| error.to_string())?;

    let mut statement = connection
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'table'
             AND name NOT LIKE 'sqlite_%'
             ORDER BY name"
        )
        .map_err(|error| error.to_string())?;

    let tables = statement
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|error| error.to_string())?;

    Ok(tables)
}

#[derive(Serialize)]
struct Agent {
    id: String,
    name: String,
    role: String,
    status: String,
}

#[tauri::command]
fn get_agents(
    db: State<'_, Mutex<rusqlite::Connection>>,
) -> Result<Vec<Agent>, String> {
    let connection = db.lock().map_err(|e| e.to_string())?;

    let mut statement = connection
        .prepare("SELECT id, name, role, status FROM agents ORDER BY name")
        .map_err(|e| e.to_string())?;

    let agents = statement
        .query_map([], |row| {
            Ok(Agent {
                id: row.get(0)?,
                name: row.get(1)?,
                role: row.get(2)?,
                status: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<Agent>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(agents)
}

#[tauri::command]
fn get_task_columns(
    db: State<'_, Mutex<rusqlite::Connection>>,
) -> Result<Vec<String>, String> {
    let connection = db.lock().map_err(|e| e.to_string())?;

    let mut statement = connection
        .prepare("PRAGMA table_info(tasks)")
        .map_err(|e| e.to_string())?;

    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(columns)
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

        .invoke_handler(tauri::generate_handler![
            greet,
            get_database_tables,
            get_agents,
            get_task_columns
        ])

        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
