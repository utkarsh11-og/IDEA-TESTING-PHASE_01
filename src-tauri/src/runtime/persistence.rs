use super::executor::AgentExecutionResult;
use rusqlite::{params, Connection};
use rusqlite::Transaction;
use super::artifacts::WrittenArtifact;

/// Create a persistent record for an agent execution.
pub fn create_execution_record(
    connection: &Connection,
    task_id: &str,
    agent_id: &str,
    provider: &str,
    model_id: &str,
) -> Result<String, String> {

    // 1. Validate provider and model information.
    if provider.trim().is_empty() {
        return Err("Provider cannot be empty.".to_string());
    }

    if model_id.trim().is_empty() {
        return Err("Model ID cannot be empty.".to_string());
    }

    // 2. Generate a unique execution ID.
    let execution_id: String = connection
        .query_row(
            "SELECT lower(hex(randomblob(16)))",
            [],
            |row| row.get(0),
        )
        .map_err(|error| {
            format!("Failed to generate execution ID: {error}")
        })?;

    // 3. Insert the execution record.
    connection
        .execute(
            "INSERT INTO executions (
                id,
                task_id,
                agent_id,
                provider,
                model_id,
                status,
                started_at
            )
            SELECT
                ?1, ?2, ?3, ?4, ?5,
                'running',
                CURRENT_TIMESTAMP
            WHERE EXISTS (
                SELECT 1
                FROM tasks t
                JOIN agents a ON a.id = t.assigned_agent_id
                WHERE t.id = ?2
                  AND t.assigned_agent_id = ?3
                  AND t.task_type = 'subtask'
                  AND t.status = 'assigned'
                  AND a.status = 'active'
            )
            AND NOT EXISTS (
                SELECT 1 FROM executions
                WHERE task_id = ?2
                  AND status = 'running'
            )",
            params![
                execution_id,
                task_id,
                agent_id,
                provider,
                model_id
            ],
        )
        .and_then(|affected| {
            if affected == 1 {
                Ok(affected)
            } else {
                Err(rusqlite::Error::QueryReturnedNoRows)
            }
        })
        .map_err(|error| {
            format!("Failed to create execution record: {error}")
        })?;

    // 4. Return the execution ID.
    Ok(execution_id)
}


/// Persist the successful completion of an agent execution.
pub fn complete_execution_record(
    connection: &Connection,
    execution_id: &str,
    result: &AgentExecutionResult,
) -> Result<(), String> {

    // 1. Convert provider metrics into SQLite-compatible types.
    let input_tokens = result.response.input_tokens
        .map(i64::try_from)
        .transpose()
        .map_err(|_| "Input token count exceeds SQLite limits".to_string())?;

    let output_tokens = result.response.output_tokens
        .map(i64::try_from)
        .transpose()
        .map_err(|_| "Output token count exceeds SQLite limits".to_string())?;

    let thinking_tokens = result.response.thinking_tokens
        .map(i64::try_from)
        .transpose()
        .map_err(|_| "Thinking token count exceeds SQLite limits".to_string())?;

    let latency_ms = i64::try_from(result.response.latency_ms)
        .map_err(|_| "Latency exceeds SQLite limits".to_string())?;

    // 2. Update execution metadata.
    let affected = connection
        .execute(
            "UPDATE executions
             SET model_id = ?1,
                 input_tokens = ?2,
                 output_tokens = ?3,
                 thinking_tokens = ?4,
                 latency_ms = ?5,
                 status = 'completed',
                 completed_at = CURRENT_TIMESTAMP,
                 error_message = NULL
             WHERE id = ?6
               AND task_id = ?7
               AND agent_id = ?8
               AND status = 'running'",
            params![
                result.response.model_id,
                input_tokens,
                output_tokens,
                thinking_tokens,
                latency_ms,
                execution_id,
                result.task_id,
                result.agent_id
            ],
        )
        .map_err(|error| {
            format!("Failed to complete execution: {error}")
        })?;

    // 3. Verify that exactly one execution was updated.
    if affected != 1 {
        return Err(
            "Execution not found, already terminated, or identity mismatch."
                .to_string()
        );
    }

    Ok(())
}
// Persist a failed agent execution.
pub fn fail_execution_record(
    connection: &Connection,
    execution_id: &str,
    error_message: &str,
) -> Result<(), String> {

    // 1. Validate the failure message.
    let error_message = error_message.trim();

    if error_message.is_empty() {
        return Err(
            "Execution error message cannot be empty.".to_string()
        );
    }

    // 2. Persist the execution failure.
    let affected = connection
        .execute(
            "UPDATE executions
             SET status = 'failed',
                 error_message = ?1,
                 completed_at = CURRENT_TIMESTAMP
             WHERE id = ?2
               AND status = 'running'",
            params![error_message, execution_id],
        )
        .map_err(|error| {
            format!("Failed to record execution failure: {error}")
        })?;

    // 3. Prevent invalid status transitions.
    if affected != 1 {
        return Err(
            "Execution not found or already terminated.".to_string()
        );
    }

    Ok(())
}


/// Register generated artifacts within a database transaction.
pub fn register_artifacts(
    transaction: &Transaction<'_>,
    execution_id: &str,
    artifacts: &[WrittenArtifact],
) -> Result<Vec<String>, String> {

    // 1. Retrieve the execution's task and agent.
    let (task_id, agent_id): (String, String) = transaction
        .query_row(
            "SELECT task_id, agent_id
             FROM executions
             WHERE id = ?1
               AND status = 'running'",
            [execution_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| {
            format!("Active execution not found: {error}")
        })?;

    let mut artifact_ids = Vec::new();

    // 2. Register each generated artifact.
    for artifact in artifacts {

        // Validate the stored file path.
        let file_path = artifact.path.to_str()
            .ok_or("Artifact path is not valid UTF-8")?;

        if !artifact.path.is_absolute() {
            return Err("Artifact path must be absolute.".to_string());
        }

        let size_bytes = i64::try_from(artifact.size_bytes)
            .map_err(|_| "Artifact size exceeds SQLite limits".to_string())?;

        // 3. Generate a unique artifact ID.
        let artifact_id: String = transaction
            .query_row(
                "SELECT lower(hex(randomblob(16)))",
                [],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;

        // 4. Determine the next artifact version.
        let current_version: i64 = transaction
            .query_row(
                "SELECT COALESCE(MAX(version), 0)
                 FROM artifacts
                 WHERE task_id = ?1
                   AND name = ?2 COLLATE NOCASE",
                params![task_id, artifact.filename],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;

        let version = current_version
            .checked_add(1)
            .ok_or("Artifact version limit exceeded")?;

        // 5. Store the artifact metadata.
        transaction
            .execute(
                "INSERT INTO artifacts (
                    id,
                    task_id,
                    execution_id,
                    name,
                    version,
                    file_path,
                    size_bytes,
                    status,
                    created_by
                )
                VALUES (
                    ?1, ?2, ?3, ?4, ?5,
                    ?6, ?7, 'submitted', ?8
                )",
                params![
                    artifact_id,
                    task_id,
                    execution_id,
                    artifact.filename,
                    version,
                    file_path,
                    size_bytes,
                    agent_id
                ],
            )
            .map_err(|error| {
                format!(
                    "Failed to register artifact '{}': {}",
                    artifact.filename,
                    error
                )
            })?;

        artifact_ids.push(artifact_id);
    }

    // 6. Return the registered artifact IDs.
    Ok(artifact_ids)
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;
    use std::path::Path;

    #[test]
    fn execution_record_creation_test() {
        let conn = database::init_db(
            Path::new(":memory:")
        ).expect("Database initialization failed");

        // 1. Create a test objective.
        conn.execute(
            "INSERT INTO tasks (id, title, task_type)
             VALUES ('OBJ-001', 'Test Objective', 'objective')",
            [],
        ).unwrap();

        // 2. Create an assigned subtask.
        conn.execute(
            "INSERT INTO tasks (
                id,
                title,
                task_type,
                parent_task_id,
                assigned_agent_id,
                status
            )
            VALUES (
                'TASK-001',
                'Test Execution',
                'subtask',
                'OBJ-001',
                'atlas',
                'assigned'
            )",
            [],
        ).unwrap();

        // 3. Create the execution record.
        let execution_id = create_execution_record(
            &conn,
            "TASK-001",
            "atlas",
            "gemini",
            "test-model",
        ).expect("Execution record creation failed");

        // 4. Retrieve the persisted execution.
        let record: (
            String,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
        ) = conn.query_row(
            "SELECT
                task_id,
                agent_id,
                provider,
                model_id,
                status,
                started_at,
                completed_at,
                error_message
             FROM executions
             WHERE id = ?1",
            [&execution_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        ).unwrap();

        // 5. Verify persisted information.
        assert_eq!(execution_id.len(), 32);
        assert_eq!(record.0, "TASK-001");
        assert_eq!(record.1, "atlas");
        assert_eq!(record.2, "gemini");
        assert_eq!(record.3, "test-model");
        assert_eq!(record.4, "running");
        assert!(!record.5.is_empty());
        assert!(record.6.is_none());
        assert!(record.7.is_none());

        // 6. Reject duplicate active executions.
        assert!(create_execution_record(
            &conn,
            "TASK-001",
            "atlas",
            "gemini",
            "test-model",
        ).is_err());

        // 7. Reject invalid task references.
        assert!(create_execution_record(
            &conn,
            "INVALID-TASK",
            "atlas",
            "gemini",
            "test-model",
        ).is_err());

        println!("\n===== EXECUTION RECORD TEST =====");
        println!("Execution ID: {}", execution_id);
        println!("Task ID: {}", record.0);
        println!("Agent ID: {}", record.1);
        println!("Provider: {}", record.2);
        println!("Model: {}", record.3);
        println!("Status: {}", record.4);
        println!("Started at: {}", record.5);

        println!("\nPASS: Execution record created");
        println!("PASS: Execution metadata verified");
        println!("PASS: Lifecycle timestamps verified");
        println!("PASS: Duplicate execution rejected");
        println!("PASS: Invalid task rejected");
    }

    #[test]
    fn execution_record_completion_test() {
        use crate::providers::gemini::GeminiResponse;

        let conn = database::init_db(Path::new(":memory:"))
            .expect("Database initialization failed");

        // 1. Prepare the test objective and subtask.
        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type)
         VALUES ('OBJ-001', 'Test Objective', 'objective');

         INSERT INTO tasks (
             id, title, task_type, parent_task_id,
             assigned_agent_id, status
         )
         VALUES (
             'TASK-001', 'Test Execution', 'subtask',
             'OBJ-001', 'atlas', 'assigned'
         );"
        ).unwrap();

        // 2. Create a running execution.
        let execution_id = create_execution_record(
            &conn,
            "TASK-001",
            "atlas",
            "gemini",
            "test-model",
        ).expect("Execution creation failed");

        // 3. Simulate a successful AI response.
        let result = AgentExecutionResult {
            task_id: "TASK-001".to_string(),
            agent_id: "atlas".to_string(),
            agent_name: "Atlas".to_string(),

            response: GeminiResponse {
                text: "Test execution successful".to_string(),
                model_id: "test-model-actual".to_string(),
                input_tokens: Some(450),
                output_tokens: Some(200),
                thinking_tokens: Some(100),
                latency_ms: 2500,
            },
        };

        // 4. Complete the execution.
        complete_execution_record(
            &conn,
            &execution_id,
            &result,
        ).expect("Execution completion failed");

        // 5. Retrieve the stored metrics.
        let record: (
            String,
            String,
            i64,
            i64,
            i64,
            i64,
            String,
            Option<String>,
        ) = conn.query_row(
            "SELECT status, model_id,
                input_tokens, output_tokens,
                thinking_tokens, latency_ms,
                completed_at, error_message
         FROM executions
         WHERE id = ?1",
            [&execution_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        ).unwrap();

        // 6. Verify the stored execution result.
        assert_eq!(record.0, "completed");
        assert_eq!(record.1, "test-model-actual");
        assert_eq!(record.2, 450);
        assert_eq!(record.3, 200);
        assert_eq!(record.4, 100);
        assert_eq!(record.5, 2500);
        assert!(!record.6.is_empty());
        assert!(record.7.is_none());

        // 7. Prevent repeated completion.
        assert!(complete_execution_record(
            &conn,
            &execution_id,
            &result,
        ).is_err());

        println!("\n===== EXECUTION COMPLETION TEST =====");
        println!("Execution ID: {}", execution_id);
        println!("Status: {}", record.0);
        println!("Model: {}", record.1);
        println!("Input tokens: {}", record.2);
        println!("Output tokens: {}", record.3);
        println!("Thinking tokens: {}", record.4);
        println!("Latency: {} ms", record.5);
        println!("Completed at: {}", record.6);

        println!("\nPASS: Execution completed");
        println!("PASS: Model information persisted");
        println!("PASS: Token consumption persisted");
        println!("PASS: Latency persisted");
        println!("PASS: Completion timestamp verified");
        println!("PASS: Duplicate completion rejected");
    }


    #[test]
    fn execution_record_failure_test() {
        let conn = database::init_db(Path::new(":memory:"))
            .expect("Database initialization failed");

        // 1. Prepare the test objective and subtask.
        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type)
         VALUES ('OBJ-001', 'Test Objective', 'objective');

         INSERT INTO tasks (
             id, title, task_type, parent_task_id,
             assigned_agent_id, status
         )
         VALUES (
             'TASK-001', 'Test Execution', 'subtask',
             'OBJ-001', 'atlas', 'assigned'
         );"
        ).unwrap();

        // 2. Create a running execution.
        let execution_id = create_execution_record(
            &conn,
            "TASK-001",
            "atlas",
            "gemini",
            "test-model",
        ).expect("Execution creation failed");

        // 3. Reject an empty failure message.
        assert!(fail_execution_record(
            &conn,
            &execution_id,
            "",
        ).is_err());

        // 4. Simulate an execution failure.
        fail_execution_record(
            &conn,
            &execution_id,
            "Gemini API request timed out",
        ).expect("Failed to persist execution failure");

        // 5. Retrieve the persisted failure information.
        let record: (String, String, String) = conn
            .query_row(
                "SELECT status, error_message, completed_at
             FROM executions
             WHERE id = ?1",
                [&execution_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                    ))
                },
            )
            .unwrap();

        // 6. Verify the failure record.
        assert_eq!(record.0, "failed");
        assert_eq!(record.1, "Gemini API request timed out");
        assert!(!record.2.is_empty());

        // 7. Prevent repeated termination.
        assert!(fail_execution_record(
            &conn,
            &execution_id,
            "Another failure",
        ).is_err());

        // 8. Reject nonexistent executions.
        assert!(fail_execution_record(
            &conn,
            "INVALID-EXECUTION",
            "Test error",
        ).is_err());

        println!("\n===== EXECUTION FAILURE TEST =====");
        println!("Execution ID: {}", execution_id);
        println!("Status: {}", record.0);
        println!("Error: {}", record.1);
        println!("Completed at: {}", record.2);

        println!("\nPASS: Execution failure persisted");
        println!("PASS: Error message verified");
        println!("PASS: Completion timestamp verified");
        println!("PASS: Empty error rejected");
        println!("PASS: Duplicate termination rejected");
        println!("PASS: Invalid execution rejected");
    }


    #[test]
    fn artifact_registration_test() {
        use crate::runtime::artifacts::write_artifacts;
        use crate::runtime::response::{
            AgentResponse,
            GeneratedArtifact,
        };

        let mut conn = database::init_db(Path::new(":memory:"))
            .expect("Database initialization failed");

        // 1. Prepare test data.
        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type)
         VALUES ('OBJ-001', 'Test Objective', 'objective');

         INSERT INTO tasks (
             id, title, task_type, parent_task_id,
             assigned_agent_id, status
         )
         VALUES (
             'TASK-001', 'Test Artifact', 'subtask',
             'OBJ-001', 'atlas', 'assigned'
         );"
        ).unwrap();

        // 2. Create an execution record.
        let execution_id = create_execution_record(
            &conn,
            "TASK-001",
            "atlas",
            "gemini",
            "test-model",
        ).expect("Execution creation failed");

        // 3. Prepare a simulated agent response.
        let response = AgentResponse {
            summary: "Calculator generated".to_string(),

            artifacts: vec![
                GeneratedArtifact {
                    filename: "calculator.py".to_string(),
                    content: "def add(a, b):\n    return a + b\n"
                        .to_string(),
                }
            ],

            blockers: vec![],
            recommendations: vec![],
        };

        // 4. Write a physical artifact.
        let workspace = tempfile::tempdir().unwrap();

        let written = write_artifacts(
            workspace.path(),
            &execution_id,
            &response,
        ).expect("Artifact writing failed");

        // 5. Register artifact metadata.
        let transaction = conn.transaction().unwrap();

        let artifact_ids = register_artifacts(
            &transaction,
            &execution_id,
            &written,
        ).expect("Artifact registration failed");

        transaction.commit().unwrap();

        assert_eq!(artifact_ids.len(), 1);

        // 6. Retrieve the persisted artifact.
        let record: (
            String,
            String,
            String,
            i64,
            String,
            i64,
            String,
            String,
        ) = conn.query_row(
            "SELECT task_id, execution_id, name,
                version, file_path, size_bytes,
                status, created_by
         FROM artifacts
         WHERE id = ?1",
            [&artifact_ids[0]],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        ).unwrap();

        // 7. Verify artifact metadata.
        assert_eq!(record.0, "TASK-001");
        assert_eq!(record.1, execution_id);
        assert_eq!(record.2, "calculator.py");
        assert_eq!(record.3, 1);
        assert!(Path::new(&record.4).is_file());
        assert_eq!(
            record.5,
            i64::try_from(written[0].size_bytes).unwrap()
        );
        assert_eq!(record.6, "submitted");
        assert_eq!(record.7, "atlas");

        // 8. Verify duplicate registration protection.
        let duplicate_transaction = conn.transaction().unwrap();

        assert!(register_artifacts(
            &duplicate_transaction,
            &execution_id,
            &written,
        ).is_err());

        duplicate_transaction.rollback().unwrap();

        println!("\n===== ARTIFACT REGISTRATION TEST =====");
        println!("Artifact ID: {}", artifact_ids[0]);
        println!("Execution ID: {}", record.1);
        println!("Filename: {}", record.2);
        println!("Version: {}", record.3);
        println!("File path: {}", record.4);
        println!("Size: {} bytes", record.5);
        println!("Status: {}", record.6);
        println!("Created by: {}", record.7);

        println!("\nPASS: Physical artifact created");
        println!("PASS: Artifact metadata persisted");
        println!("PASS: Execution association verified");
        println!("PASS: Artifact version initialized");
        println!("PASS: Duplicate registration rejected");
    }


    #[test]
    fn integrated_execution_persistence_test() {
        use crate::providers::gemini::GeminiResponse;
        use crate::runtime::executor::process_execution_result;
        use serde_json::json;

        let mut conn = database::init_db(Path::new(":memory:"))
            .expect("Database initialization failed");

        let workspace = tempfile::tempdir().unwrap();

        // 1. Prepare an objective and assigned subtask.
        conn.execute_batch(
            "INSERT INTO tasks (id, title, task_type)
         VALUES ('OBJ-001', 'Develop Calculator', 'objective');

         INSERT INTO tasks (
             id, title, task_type, parent_task_id,
             assigned_agent_id, status
         )
         VALUES (
             'TASK-001', 'Implement Calculator', 'subtask',
             'OBJ-001', 'forge', 'assigned'
         );"
        ).unwrap();

        // 2. Simulate three execution attempts.
        for attempt in 1..=3 {

            let execution_id = create_execution_record(
                &conn,
                "TASK-001",
                "forge",
                "gemini",
                "test-model",
            ).expect("Execution creation failed");

            // 3. Simulate a structured AI response.
            let content = format!(
                "# Attempt {}\ndef add(a, b):\n    return a + b\n",
                attempt
            );

            let raw_response = json!({
            "summary": "Calculator generated",
            "artifacts": [{
                "filename": "calculator.py",
                "content": content
            }],
            "blockers": [],
            "recommendations": []
        }).to_string();

            let mut result = AgentExecutionResult {
                task_id: "TASK-001".to_string(),
                agent_id: "forge".to_string(),
                agent_name: "Forge".to_string(),

                response: GeminiResponse {
                    text: raw_response,
                    model_id: "test-model".to_string(),
                    input_tokens: Some(300),
                    output_tokens: Some(150),
                    thinking_tokens: Some(50),
                    latency_ms: 2000,
                },
            };

            // 4. Process the response and write artifacts.
            let processed = process_execution_result(
                &result,
                workspace.path(),
                &execution_id,
            ).expect("Response processing failed");

            assert_eq!(processed.artifacts.len(), 1);

            // 5. Begin atomic database persistence.
            let transaction = conn.transaction().unwrap();

            let artifact_ids = register_artifacts(
                &transaction,
                &execution_id,
                &processed.artifacts,
            ).expect("Artifact registration failed");

            assert_eq!(artifact_ids.len(), 1);

            // 6. Simulate a persistence failure on attempt 2.
            if attempt == 2 {

                // Introduce an agent identity mismatch.
                result.agent_id = "atlas".to_string();

                assert!(complete_execution_record(
                    &transaction,
                    &execution_id,
                    &result,
                ).is_err());

                // Roll back the registered artifact.
                transaction.rollback().unwrap();

                // Verify that no metadata survived the rollback.
                let count: i64 = conn.query_row(
                    "SELECT COUNT(*)
                 FROM artifacts
                 WHERE execution_id = ?1",
                    [&execution_id],
                    |row| row.get(0),
                ).unwrap();

                assert_eq!(count, 0);

                // Persist the failed execution.
                fail_execution_record(
                    &conn,
                    &execution_id,
                    "Simulated execution identity mismatch",
                ).expect("Failure persistence failed");

                println!("PASS: Failed execution recorded");
                println!("PASS: Artifact registration rolled back");

                continue;
            }

            // 7. Complete successful executions.
            complete_execution_record(
                &transaction,
                &execution_id,
                &result,
            ).expect("Execution completion failed");

            transaction.commit().unwrap();

            println!("PASS: Execution {} committed", attempt);
        }

        // 8. Verify total execution history.
        let completed_count: i64 = conn.query_row(
            "SELECT COUNT(*)
         FROM executions
         WHERE status = 'completed'",
            [],
            |row| row.get(0),
        ).unwrap();

        let failed_count: i64 = conn.query_row(
            "SELECT COUNT(*)
         FROM executions
         WHERE status = 'failed'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(completed_count, 2);
        assert_eq!(failed_count, 1);

        // 9. Retrieve the registered artifact versions.
        let mut statement = conn.prepare(
            "SELECT version, file_path
         FROM artifacts
         WHERE task_id = 'TASK-001'
         ORDER BY version"
        ).unwrap();

        let artifacts = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        // 10. Verify versioning and file preservation.
        assert_eq!(artifacts.len(), 2);

        assert_eq!(artifacts[0].0, 1);
        assert_eq!(artifacts[1].0, 2);

        assert_ne!(artifacts[0].1, artifacts[1].1);

        let first_content =
            std::fs::read_to_string(&artifacts[0].1).unwrap();

        let second_content =
            std::fs::read_to_string(&artifacts[1].1).unwrap();

        assert!(first_content.contains("# Attempt 1"));
        assert!(second_content.contains("# Attempt 3"));

        println!("\n===== INTEGRATED PERSISTENCE TEST =====");
        println!("Completed executions: {}", completed_count);
        println!("Failed executions: {}", failed_count);
        println!("Registered artifacts: {}", artifacts.len());

        println!("\nPASS: Execution history preserved");
        println!("PASS: Artifact versioning verified");
        println!("PASS: Database rollback verified");
        println!("PASS: Original artifact preserved");
        println!("PASS: Successful retry verified");
        println!("PASS: Integrated persistence verified");
    }

}