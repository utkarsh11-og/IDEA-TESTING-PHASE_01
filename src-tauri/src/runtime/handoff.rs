use rusqlite::{params, Connection};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

const MAX_INPUT_BYTES: usize = 1024 * 1024;
const MAX_INPUT_ARTIFACTS: usize = 32;

#[derive(Debug, Serialize)]
pub struct PrerequisiteArtifact {
    pub artifact_id: String,
    pub source_task_id: String,
    pub source_task_title: String,
    pub filename: String,
    pub version: i64,
    pub content: String,
}

/// Retrieve actual artifact contents from completed prerequisites.
pub fn load_prerequisite_artifacts(
    conn: &Connection,
    task_id: &str,
    objective_id: &str,
    workspace: &Path,
) -> Result<Vec<PrerequisiteArtifact>, String> {
    // 1. Retrieve direct and indirect prerequisite artifacts.
    let mut statement = conn.prepare(
        "WITH RECURSIVE prerequisite_ids(id) AS (
            SELECT depends_on_task_id
            FROM task_dependencies
            WHERE task_id = ?1

            UNION

            SELECT td.depends_on_task_id
            FROM task_dependencies td
            JOIN prerequisite_ids p ON td.task_id = p.id
        )
        SELECT
            a.id,
            t.id,
            t.title,
            a.name,
            a.version,
            a.file_path,
            e.id
        FROM prerequisite_ids p
        JOIN tasks t ON t.id = p.id
        JOIN executions e ON e.task_id = t.id
        JOIN artifacts a
            ON a.execution_id = e.id
            AND a.task_id = t.id
        WHERE t.parent_task_id = ?2
          AND t.status = 'completed'
          AND e.status = 'completed'
          AND e.id = (
              SELECT id FROM executions
              WHERE task_id = t.id
              ORDER BY rowid DESC
              LIMIT 1
          )
          AND a.status IN (
              'submitted', 'under_review', 'approved'
          )
        ORDER BY t.id, a.name, a.id
        LIMIT 33"
    ).map_err(|error| error.to_string())?;

    let records = statement.query_map(
        params![task_id, objective_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        },
    )
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    read_artifact_records(records, workspace)
}

type ArtifactRecord = (
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
);

fn read_artifact_records(
    records: Vec<ArtifactRecord>,
    workspace: &Path,
) -> Result<Vec<PrerequisiteArtifact>, String> {


    if records.len() > MAX_INPUT_ARTIFACTS {
        return Err("Too many prerequisite artifacts".to_string());
    }

    if records.is_empty() {
        return Ok(Vec::new());
    }

    let canonical_workspace = fs::canonicalize(workspace)
        .map_err(|_| "Artifact workspace unavailable".to_string())?;

    let mut artifacts = Vec::new();
    let mut total_bytes = 0;

    // 2. Safely retrieve artifact contents.
    for (
        artifact_id,
        source_task_id,
        source_task_title,
        filename,
        version,
        stored_path,
        execution_id,
    ) in records {
        if execution_id.len() != 32
            || !execution_id.chars().all(
            |character| character.is_ascii_hexdigit()
        )
        {
            return Err("Invalid artifact execution ID".to_string());
        }

        if filename.trim().is_empty()
            || filename.contains('/')
            || filename.contains('\\')
            || Path::new(&filename).file_name()
            .and_then(|name| name.to_str())
            != Some(filename.as_str())
        {
            return Err("Invalid prerequisite filename".to_string());
        }

        let expected_path = workspace
            .join(&execution_id)
            .join(&filename);

        if Path::new(&stored_path) != expected_path.as_path() {
            return Err("Unexpected artifact file path".to_string());
        }

        let canonical_path = fs::canonicalize(&expected_path)
            .map_err(|_| {
                format!("Prerequisite artifact unavailable: {}", filename)
            })?;

        let allowed_path = canonical_workspace
            .join(&execution_id)
            .join(&filename);

        if canonical_path != allowed_path {
            return Err("Unsafe prerequisite artifact path".to_string());
        }

        if !canonical_path.is_file() {
            return Err("Prerequisite artifact is not a file".to_string());
        }

        // 3. Enforce a bounded total input size.
        let remaining = MAX_INPUT_BYTES - total_bytes;

        let file = fs::File::open(&canonical_path)
            .map_err(|_| {
                format!("Cannot read prerequisite artifact: {}", filename)
            })?;

        let mut bytes = Vec::new();

        file.take((remaining + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| {
                format!("Failed to read artifact: {}", filename)
            })?;

        if bytes.len() > remaining {
            return Err(
                "Prerequisite artifact size limit exceeded".to_string()
            );
        }

        total_bytes += bytes.len();

        let content = String::from_utf8(bytes)
            .map_err(|_| {
                format!("Artifact is not valid UTF-8: {}", filename)
            })?;

        artifacts.push(PrerequisiteArtifact {
            artifact_id,
            source_task_id,
            source_task_title,
            filename,
            version,
            content,
        });
    }

    Ok(artifacts)
}


/// Retrieve the latest deliverables belonging to an objective.
pub fn load_objective_artifacts(
    conn: &Connection,
    objective_id: &str,
    workspace: &Path,
) -> Result<Vec<PrerequisiteArtifact>, String> {

    let mut statement = conn.prepare(
        "SELECT
            a.id,
            t.id,
            t.title,
            a.name,
            a.version,
            a.file_path,
            e.id
         FROM tasks t
         JOIN executions e ON e.task_id = t.id
         JOIN artifacts a
            ON a.execution_id = e.id
            AND a.task_id = t.id
         WHERE t.parent_task_id = ?1
           AND t.task_type = 'subtask'
           AND t.status = 'completed'
           AND e.status = 'completed'
           AND e.id = (
               SELECT id FROM executions
               WHERE task_id = t.id
               ORDER BY rowid DESC
               LIMIT 1
           )
           AND a.status IN (
               'submitted', 'under_review', 'approved'
           )
         ORDER BY t.id, a.name, a.id
         LIMIT 33"
    ).map_err(|error| error.to_string())?;

    let records = statement.query_map(
        [objective_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ))
        },
    )
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    read_artifact_records(records, workspace)
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;
    use crate::runtime::executor::initialize_execution_with_workspace;
    use std::path::PathBuf;

    struct TestWorkspace(PathBuf);

    impl Drop for TestWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup() -> (Connection, TestWorkspace) {
        let conn = database::init_db(
            Path::new(":memory:")
        ).unwrap();

        let unique_id: String = conn.query_row(
            "SELECT lower(hex(randomblob(16)))",
            [],
            |row| row.get(0),
        ).unwrap();

        let workspace = TestWorkspace(
            std::env::temp_dir().join(
                format!("idea-handoff-{}", unique_id)
            )
        );

        fs::create_dir(&workspace.0).unwrap();

        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type, status)
             VALUES ('OBJ', 'Calculator', 'objective', 'analyzed');

             INSERT INTO tasks (
                 id, title, task_type, parent_task_id,
                 assigned_agent_id, status
             )
             VALUES
                 ('T1', 'Requirements', 'subtask',
                  'OBJ', 'atlas', 'completed'),

                 ('T2', 'Implementation', 'subtask',
                  'OBJ', 'forge', 'completed'),

                 ('T3', 'Verification', 'subtask',
                  'OBJ', 'sentinel', 'assigned'),

                 ('T4', 'Unrelated work', 'subtask',
                  'OBJ', 'forge', 'completed');

             INSERT INTO task_dependencies
                 (task_id, depends_on_task_id)
             VALUES ('T2', 'T1'), ('T3', 'T2');"
        ).unwrap();

        let fixtures = [
            (
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "T1",
                "atlas",
                "requirements.md",
                "ATLAS_HANDOFF_OK",
            ),
            (
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "T2",
                "forge",
                "calculator.py",
                "# FORGE_HANDOFF_OK",
            ),
            (
                "cccccccccccccccccccccccccccccccc",
                "T4",
                "forge",
                "unrelated.txt",
                "UNRELATED_CONTENT",
            ),
        ];

        for (execution, task, agent, filename, content) in fixtures {
            let directory = workspace.0.join(execution);

            fs::create_dir(&directory).unwrap();

            let path = directory.join(filename);

            fs::write(&path, content).unwrap();

            conn.execute(
                "INSERT INTO executions (
                    id, task_id, agent_id, provider,
                    model_id, status, started_at, completed_at
                )
                VALUES (
                    ?1, ?2, ?3, 'gemini', 'test-model',
                    'completed',
                    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
                )",
                params![execution, task, agent],
            ).unwrap();

            conn.execute(
                "INSERT INTO artifacts (
                    id, task_id, name, version,
                    file_path, status, created_by,
                    execution_id, size_bytes
                )
                VALUES (
                    ?1, ?2, ?3, 1, ?4,
                    'submitted', ?5, ?6, ?7
                )",
                params![
                    format!("ART-{}", task),
                    task,
                    filename,
                    path.to_str().unwrap(),
                    agent,
                    execution,
                    content.len() as i64
                ],
            ).unwrap();
        }

        (conn, workspace)
    }

    #[test]
    fn prerequisite_artifact_handoff_test() {
        let (mut conn, workspace) = setup();

        // Forge receives Atlas's deliverable.
        let forge_inputs = load_prerequisite_artifacts(
            &conn,
            "T2",
            "OBJ",
            &workspace.0,
        ).unwrap();

        assert_eq!(forge_inputs.len(), 1);
        assert_eq!(
            forge_inputs[0].content,
            "ATLAS_HANDOFF_OK"
        );

        // Sentinel receives both Atlas's and Forge's deliverables.
        let sentinel_inputs = load_prerequisite_artifacts(
            &conn,
            "T3",
            "OBJ",
            &workspace.0,
        ).unwrap();

        assert_eq!(sentinel_inputs.len(), 2);

        // Verify the actual production initialization path.
        let (_, prepared) = initialize_execution_with_workspace(
            &mut conn,
            "T3",
            "test-model",
            &workspace.0,
        ).unwrap();

        assert!(
            prepared.instructions.contains("ATLAS_HANDOFF_OK")
        );

        assert!(
            prepared.instructions.contains("FORGE_HANDOFF_OK")
        );

        assert!(
            !prepared.instructions.contains("UNRELATED_CONTENT")
        );

        println!("PASS: Direct prerequisite handoff");
        println!("PASS: Indirect prerequisite handoff");
        println!("PASS: Artifact contents included in AI prompt");
        println!("PASS: Unrelated artifacts excluded");
    }

    #[test]
    fn rejected_artifact_exclusion_test() {
        let (conn, workspace) = setup();

        conn.execute(
            "UPDATE artifacts
             SET status = 'rejected'
             WHERE id = 'ART-T1'",
            [],
        ).unwrap();

        let artifacts = load_prerequisite_artifacts(
            &conn,
            "T3",
            "OBJ",
            &workspace.0,
        ).unwrap();

        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].source_task_id, "T2");

        println!("PASS: Rejected artifact excluded");
    }

    #[test]
    fn unsafe_artifact_path_test() {
        let (mut conn, workspace) = setup();

        conn.execute(
            "UPDATE artifacts
             SET file_path = '/invalid/requirements.md'
             WHERE id = 'ART-T1'",
            [],
        ).unwrap();

        assert!(
            initialize_execution_with_workspace(
                &mut conn,
                "T3",
                "test-model",
                &workspace.0,
            ).is_err()
        );

        let status: String = conn.query_row(
            "SELECT status FROM tasks WHERE id = 'T3'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(status, "assigned");

        let executions: i64 = conn.query_row(
            "SELECT COUNT(*) FROM executions
             WHERE task_id = 'T3'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(executions, 0);

        println!("PASS: Unsafe artifact path rejected");
        println!("PASS: Task status preserved");
        println!("PASS: Invalid execution prevented");
    }
}

