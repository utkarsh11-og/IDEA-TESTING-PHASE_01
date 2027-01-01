use rusqlite::{params, Connection, OptionalExtension};

/// Claim an analyzed objective for automatic execution.
pub fn begin_objective(
    conn: &Connection,
    objective_id: &str,
) -> Result<(), String> {

    let tx = conn.unchecked_transaction()
        .map_err(|error| error.to_string())?;

    // Claim a new or recoverable failed objective.
    let affected = tx.execute(
        "UPDATE tasks
         SET status = 'running',
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1
           AND task_type = 'objective'

           AND (
               SELECT COUNT(*) FROM tasks
               WHERE parent_task_id = ?1
                 AND task_type = 'subtask'
           ) BETWEEN 1 AND 12

           AND NOT EXISTS (
               SELECT 1
               FROM executions e
               JOIN tasks t ON t.id = e.task_id
               WHERE t.parent_task_id = ?1
                 AND e.status = 'running'
           )

           AND (
               (
                   status = 'analyzed'

AND EXISTS (
    SELECT 1 FROM tasks
    WHERE parent_task_id = ?1
      AND task_type = 'subtask'
      AND status = 'assigned'
)

AND NOT EXISTS (
    SELECT 1 FROM tasks
    WHERE parent_task_id = ?1
      AND status NOT IN (
          'assigned',
          'completed'
      )
)

               OR

               (
                   status = 'failed'

                   AND EXISTS (
                       SELECT 1 FROM tasks
                       WHERE parent_task_id = ?1
                         AND task_type = 'subtask'
                         AND status = 'failed'
                   )

                   AND NOT EXISTS (
                       SELECT 1 FROM tasks
                       WHERE parent_task_id = ?1
                         AND status NOT IN (
                             'assigned',
                             'completed',
                             'failed'
                         )
                   )

                   AND NOT EXISTS (
                       SELECT 1 FROM tasks t
                       WHERE t.parent_task_id = ?1
                         AND t.status = 'failed'
                         AND (
                             COALESCE((
                                 SELECT e.status
                                 FROM executions e
                                 WHERE e.task_id = t.id
                                 ORDER BY e.rowid DESC
                                 LIMIT 1
                             ), '') != 'failed'

                             OR

                             (
                                 SELECT COUNT(*)
                                 FROM executions e
                                 WHERE e.task_id = t.id
                             ) >= 3
                         )
                   )
               )
           )",
        [objective_id],
    ).map_err(|error| error.to_string())?;

    if affected != 1 {
        return Err(
            "Objective is unavailable for execution or retry"
                .to_string()
        );
    }

    // Reset only failed subtasks.
    tx.execute(
        "UPDATE tasks
         SET status = 'assigned',
             updated_at = CURRENT_TIMESTAMP
         WHERE parent_task_id = ?1
           AND task_type = 'subtask'
           AND status = 'failed'",
        [objective_id],
    ).map_err(|error| error.to_string())?;

    tx.commit()
        .map_err(|error| error.to_string())?;

    Ok(())
}

/// Select the next executable subtask.
pub fn next_ready_task(
    conn: &Connection,
    objective_id: &str,
) -> Result<Option<String>, String> {
    let running: bool = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM tasks
            WHERE id = ?1
              AND task_type = 'objective'
              AND status = 'running'
        )",
        [objective_id],
        |row| row.get(0),
    ).map_err(|error| error.to_string())?;

    if !running {
        return Err("Objective is not running".to_string());
    }

    // Stop on unexpected or unsuccessful task states.
    let blocked: i64 = conn.query_row(
        "SELECT COUNT(*) FROM tasks
         WHERE parent_task_id = ?1
           AND status NOT IN ('assigned', 'completed')",
        [objective_id],
        |row| row.get(0),
    ).map_err(|error| error.to_string())?;

    if blocked != 0 {
        return Err(
            "Objective contains blocked or unfinished executions".to_string()
        );
    }

    let remaining: i64 = conn.query_row(
        "SELECT COUNT(*) FROM tasks
         WHERE parent_task_id = ?1
           AND task_type = 'subtask'
           AND status != 'completed'",
        [objective_id],
        |row| row.get(0),
    ).map_err(|error| error.to_string())?;

    if remaining == 0 {
        return Ok(None);
    }

    let ready = conn.query_row(
        "SELECT t.id
         FROM tasks t
         WHERE t.parent_task_id = ?1
           AND t.task_type = 'subtask'
           AND t.status = 'assigned'
           AND NOT EXISTS (
               SELECT 1
               FROM task_dependencies d
               LEFT JOIN tasks p
                   ON p.id = d.depends_on_task_id
               WHERE d.task_id = t.id
                 AND (
                     p.id IS NULL
                     OR p.status != 'completed'
                     OR p.parent_task_id IS NOT t.parent_task_id
                 )
           )
         ORDER BY t.created_at, t.id
         LIMIT 1",
        [objective_id],
        |row| row.get::<_, String>(0),
    )
        .optional()
        .map_err(|error| error.to_string())?;

    if ready.is_none() {
        return Err(
            "No executable subtask found: dependencies blocked".to_string()
        );
    }

    Ok(ready)
}

/// Release successfully generated deliverables for handoff.
/// This does not approve the artifacts.
pub fn release_subtask(
    conn: &Connection,
    objective_id: &str,
    task_id: &str,
    execution_id: &str,
) -> Result<(), String> {
    let affected = conn.execute(
        "UPDATE tasks
         SET status = 'completed',
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1
           AND parent_task_id = ?2
           AND task_type = 'subtask'
           AND status = 'verifying'
           AND EXISTS (
               SELECT 1 FROM executions e
               JOIN artifacts a ON a.execution_id = e.id
               WHERE e.id = ?3
                 AND e.task_id = ?1
                 AND e.status = 'completed'
                 AND a.task_id = ?1
                 AND a.status IN (
                     'submitted', 'under_review', 'approved'
                 )
                 AND e.id = (
                     SELECT id FROM executions
                     WHERE task_id = ?1
                     ORDER BY rowid DESC
                     LIMIT 1
                 )
           )
           AND EXISTS (
               SELECT 1 FROM tasks
               WHERE id = ?2
                 AND status = 'running'
           )",
        params![task_id, objective_id, execution_id],
    ).map_err(|error| error.to_string())?;

    if affected != 1 {
        return Err(
            "Subtask has no eligible completed execution or deliverable"
                .to_string()
        );
    }

    Ok(())
}

/// Move the finished objective to final verification.
pub fn finish_objective(
    conn: &Connection,
    objective_id: &str,
) -> Result<(), String> {
    let affected = conn.execute(
        "UPDATE tasks
         SET status = 'verifying',
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1
           AND task_type = 'objective'
           AND status = 'running'
           AND EXISTS (
               SELECT 1 FROM tasks
               WHERE parent_task_id = ?1
           )
           AND NOT EXISTS (
               SELECT 1 FROM tasks
               WHERE parent_task_id = ?1
                 AND status != 'completed'
           )",
        [objective_id],
    ).map_err(|error| error.to_string())?;

    if affected != 1 {
        return Err(
            "Objective is not ready for final verification".to_string()
        );
    }

    Ok(())
}

/// Stop an unsuccessful objective.
pub fn fail_objective(
    conn: &Connection,
    objective_id: &str,
) -> Result<(), String> {
    let affected = conn.execute(
        "UPDATE tasks
         SET status = 'failed',
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1
           AND task_type = 'objective'
           AND status = 'running'",
        [objective_id],
    ).map_err(|error| error.to_string())?;

    if affected != 1 {
        return Err("Could not record objective failure".to_string());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;
    use std::path::Path;

    fn setup() -> Connection {
        let conn = database::init_db(
            Path::new(":memory:")
        ).unwrap();

        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type, status)
             VALUES ('OBJ', 'Calculator', 'objective', 'analyzed');

             INSERT INTO tasks (
                 id, title, task_type, parent_task_id,
                 assigned_agent_id, status
             )
             VALUES
                 ('T1', 'Requirements', 'subtask',
                  'OBJ', 'atlas', 'assigned'),
                 ('T2', 'Implementation', 'subtask',
                  'OBJ', 'forge', 'assigned'),
                 ('T3', 'Verification', 'subtask',
                  'OBJ', 'sentinel', 'assigned');

             INSERT INTO task_dependencies
                 (task_id, depends_on_task_id)
             VALUES ('T2', 'T1'), ('T3', 'T2');"
        ).unwrap();

        conn
    }

    #[test]
    fn scheduler_execution_order_test() {
        let conn = setup();

        begin_objective(&conn, "OBJ").unwrap();

        assert!(begin_objective(&conn, "OBJ").is_err());
        assert!(finish_objective(&conn, "OBJ").is_err());

        for expected in ["T1", "T2", "T3"] {
            assert_eq!(
                next_ready_task(&conn, "OBJ").unwrap(),
                Some(expected.to_string())
            );

            // Simulate completed work for scheduling tests.
            conn.execute(
                "UPDATE tasks SET status = 'completed'
                 WHERE id = ?1",
                [expected],
            ).unwrap();
        }

        assert_eq!(
            next_ready_task(&conn, "OBJ").unwrap(),
            None
        );

        finish_objective(&conn, "OBJ").unwrap();

        let status: String = conn.query_row(
            "SELECT status FROM tasks WHERE id = 'OBJ'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(status, "verifying");

        println!("PASS: Correct dependency execution order");
        println!("PASS: Duplicate objective execution rejected");
        println!("PASS: Premature finalization rejected");
        println!("PASS: Objective transitioned to verifying");
    }

    #[test]
    fn scheduler_release_test() {
        let conn = setup();

        begin_objective(&conn, "OBJ").unwrap();

        conn.execute_batch(
            "UPDATE tasks SET status = 'verifying'
             WHERE id = 'T1';

             INSERT INTO executions (
                 id, task_id, agent_id, provider,
                 model_id, status
             )
             VALUES (
                 'EXEC-001', 'T1', 'atlas',
                 'gemini', 'test-model', 'completed'
             );"
        ).unwrap();

        // Execution without a deliverable must not be released.
        assert!(
            release_subtask(
                &conn, "OBJ", "T1", "EXEC-001"
            ).is_err()
        );

        // Insert simulated artifact metadata.
        conn.execute_batch(
            "INSERT INTO artifacts (
                 id, task_id, name, version,
                 file_path, status, created_by,
                 execution_id
             )
             VALUES (
                 'ART-001', 'T1', 'requirements.md', 1,
                 '/test/requirements.md',
                 'submitted', 'atlas', 'EXEC-001'
             );"
        ).unwrap();

        release_subtask(
            &conn, "OBJ", "T1", "EXEC-001"
        ).unwrap();

        assert_eq!(
            next_ready_task(&conn, "OBJ").unwrap(),
            Some("T2".to_string())
        );

        assert!(
            release_subtask(
                &conn, "OBJ", "T1", "EXEC-001"
            ).is_err()
        );

        println!("PASS: Missing deliverable rejected");
        println!("PASS: Successful subtask released");
        println!("PASS: Dependent subtask unlocked");
        println!("PASS: Duplicate release rejected");
    }

    #[test]
    fn scheduler_failure_test() {
        let conn = setup();

        begin_objective(&conn, "OBJ").unwrap();

        conn.execute(
            "UPDATE tasks SET status = 'failed'
             WHERE id = 'T1'",
            [],
        ).unwrap();

        assert!(next_ready_task(&conn, "OBJ").is_err());

        fail_objective(&conn, "OBJ").unwrap();

        let status: String = conn.query_row(
            "SELECT status FROM tasks WHERE id = 'OBJ'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(status, "failed");

        println!("PASS: Failed prerequisite stops scheduling");
        println!("PASS: Objective failure persisted");
    }
}

