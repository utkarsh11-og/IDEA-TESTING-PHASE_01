
use rusqlite::Connection;
use std::fs;
use std::path::Path;

/// Initialize IDEA's local SQLite database.
pub fn init_db(
    db_path: &Path,
) -> Result<Connection, Box<dyn std::error::Error + Send + Sync>> {

    // Create the parent directory if necessary.
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    // Open an existing database or create a new one.
    let conn = Connection::open(db_path)?;

    // Enable foreign key enforcement.
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;

    // Create IDEA's initial database schema.
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS agents (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            role TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'active'
                CHECK(status IN ('active', 'inactive')),
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );

        CREATE TABLE IF NOT EXISTS tasks (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT,
            status TEXT NOT NULL DEFAULT 'created'
                CHECK(status IN (
                    'created', 'analyzed', 'assigned',
                    'running', 'verifying', 'completed',
                    'failed', 'cancelled'
                )),
            assigned_agent_id TEXT,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (assigned_agent_id) REFERENCES agents(id)
        );

        CREATE TABLE IF NOT EXISTS task_dependencies (
            task_id TEXT NOT NULL,
            depends_on_task_id TEXT NOT NULL,
            PRIMARY KEY (task_id, depends_on_task_id),
            CHECK(task_id != depends_on_task_id),
            FOREIGN KEY (task_id) REFERENCES tasks(id),
            FOREIGN KEY (depends_on_task_id) REFERENCES tasks(id)
        );

        CREATE TABLE IF NOT EXISTS artifacts (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            name TEXT NOT NULL,
            version INTEGER NOT NULL,
            file_path TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'submitted'
                CHECK(status IN (
                    'submitted', 'under_review',
                    'rejected', 'approved', 'archived'
                )),
            created_by TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            UNIQUE(task_id, name, version),
            FOREIGN KEY (task_id) REFERENCES tasks(id)
        );

        CREATE TABLE IF NOT EXISTS artifact_reviews (
            id TEXT PRIMARY KEY,
            artifact_id TEXT NOT NULL,
            reviewer TEXT NOT NULL,
            status TEXT NOT NULL
                CHECK(status IN ('approved', 'rejected')),
            report_json TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (artifact_id) REFERENCES artifacts(id)
        );

        CREATE TABLE IF NOT EXISTS messages (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            sender TEXT NOT NULL,
            recipient TEXT NOT NULL,
            content TEXT NOT NULL,
            message_type TEXT NOT NULL,
            priority TEXT NOT NULL
                CHECK(priority IN (
                    'urgent', 'high', 'medium',
                    'low', 'not_needed'
                )),
            status TEXT NOT NULL DEFAULT 'pending'
                CHECK(status IN (
                    'pending', 'approved', 'delivered',
                    'rejected', 'redirected', 'completed'
                )),
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (task_id) REFERENCES tasks(id)
        );

        CREATE TABLE IF NOT EXISTS executions (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            agent_id TEXT NOT NULL,
            provider TEXT NOT NULL,
            model_id TEXT NOT NULL,
            effort_preset TEXT,
            actual_effort TEXT,
            input_tokens INTEGER DEFAULT 0,
            output_tokens INTEGER DEFAULT 0,
            thinking_tokens INTEGER DEFAULT 0,
            estimated_cost REAL DEFAULT 0,
            latency_ms INTEGER DEFAULT 0,
            status TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
            FOREIGN KEY (task_id) REFERENCES tasks(id),
            FOREIGN KEY (agent_id) REFERENCES agents(id)
        );

        CREATE INDEX IF NOT EXISTS idx_tasks_status
            ON tasks(status);

        CREATE INDEX IF NOT EXISTS idx_artifacts_task
            ON artifacts(task_id);

        CREATE INDEX IF NOT EXISTS idx_messages_task
            ON messages(task_id);

        CREATE INDEX IF NOT EXISTS idx_executions_task
            ON executions(task_id);
        "
    )?;


    // Register IDEA's initial agents.
    conn.execute(
        "INSERT OR IGNORE INTO agents (id, name, role)
        VALUES (?1, ?2, ?3)",
        ("atlas", "Atlas", "Planning and Research"),
    )?;

    conn.execute(
        "INSERT OR IGNORE INTO agents (id, name, role)
        VALUES (?1, ?2, ?3)",
        ("forge", "Forge", "Development and Implementation"),
    )?;

    conn.execute(
        "INSERT OR IGNORE INTO agents (id, name, role)
         VALUES (?1, ?2, ?3)",
        ("sentinel", "Sentinel", "Quality Assurance and Verification"),
    )?;


    // Add task hierarchy support to existing databases.
    // Check whether the new columns already exist.

    let mut task_columns = conn.prepare(
        "PRAGMA table_info(tasks)"
    )?;

    let existing_columns = task_columns
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<String>, _>>()?;

    drop(task_columns);

    // Identify whether a task is an objective or a subtask.
    if !existing_columns.iter().any(|column| column == "task_type") {
        conn.execute_batch(
            "ALTER TABLE tasks
             ADD COLUMN task_type TEXT NOT NULL DEFAULT 'objective'
             CHECK(task_type IN ('objective', 'subtask'));"
        )?;
    }

    // Link subtasks to their parent objective.
    if !existing_columns.iter().any(|column| column == "parent_task_id") {
        conn.execute_batch(
            "ALTER TABLE tasks
             ADD COLUMN parent_task_id TEXT
             REFERENCES tasks(id);"
        )?;
    }

    // Improve retrieval of subtasks belonging to an objective.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tasks_parent
         ON tasks(parent_task_id);"
    )?;


    Ok(conn)
}
