use rusqlite::{params, Transaction};

use super::response::AgentResponse;

/// Persist agent communications for Master processing.
///
/// Uses the caller's transaction to keep communications
/// consistent with the execution lifecycle.
pub fn persist_agent_messages(
    tx: &Transaction<'_>,
    task_id: &str,
    sender: &str,
    response: &AgentResponse,
) -> Result<(), String> {

    let message_groups = [
        ("blocker", "high", &response.blockers),
        ("recommendation", "low", &response.recommendations),
    ];

    for (message_type, priority, messages) in message_groups {
        for content in messages {
            let content = content.trim();

            if content.is_empty() {
                continue;
            }

            tx.execute(
                "INSERT INTO messages (
                    id,
                    task_id,
                    sender,
                    recipient,
                    content,
                    message_type,
                    priority,
                    status
                 )
                 VALUES (
                    lower(hex(randomblob(16))),
                    ?1,
                    ?2,
                    'master',
                    ?3,
                    ?4,
                    ?5,
                    'pending'
                 )",
                params![
                    task_id,
                    sender,
                    content,
                    message_type,
                    priority
                ],
            ).map_err(|error| {
                format!(
                    "Communication persistence failed: {}",
                    error
                )
            })?;
        }
    }

    Ok(())
}


/// A pending communication for the Master Orchestrator.
#[derive(Debug, serde::Serialize)]
pub struct BufferedMessage {
    pub id: String,
    pub task_id: String,
    pub task_status: String,
    pub sender: String,
    pub content: String,
    pub message_type: String,
    pub priority: String,
}

/// Retrieve pending Master communications for an objective.
pub fn load_pending_messages(
    conn: &rusqlite::Connection,
    objective_id: &str,
) -> Result<Vec<BufferedMessage>, String> {

    let mut statement = conn.prepare(
        "SELECT
            m.id,
            m.task_id,
            t.status,
            m.sender,
            m.content,
            m.message_type,
            m.priority
         FROM messages m
         JOIN tasks t ON t.id = m.task_id
         WHERE m.recipient = 'master'
           AND m.status = 'pending'
           AND (
               t.id = ?1
               OR t.parent_task_id = ?1
           )
         ORDER BY
            CASE m.priority
                WHEN 'urgent' THEN 1
                WHEN 'high' THEN 2
                WHEN 'medium' THEN 3
                WHEN 'low' THEN 4
                WHEN 'not_needed' THEN 5
                ELSE 6
            END,
            m.created_at,
            m.rowid"
    ).map_err(|error| error.to_string())?;

    let rows = statement.query_map(
        [objective_id],
        |row| {
            Ok(BufferedMessage {
                id: row.get(0)?,
                task_id: row.get(1)?,
                task_status: row.get(2)?,
                sender: row.get(3)?,
                content: row.get(4)?,
                message_type: row.get(5)?,
                priority: row.get(6)?,
            })
        },
    ).map_err(|error| error.to_string())?;

    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}


#[derive(Debug, serde::Deserialize, serde::Serialize)]
pub struct CorrectionRequest {
    pub instructions: String,
    pub expected_filenames: Vec<String>,
    pub rejected_artifacts: serde_json::Value,
}

/// Retrieve pending correction instructions for an assigned agent.
pub fn load_task_corrections(
    conn: &rusqlite::Connection,
    task_id: &str,
    agent_id: &str,
) -> Result<Vec<CorrectionRequest>, String> {

    let mut statement = conn.prepare(
        "SELECT content FROM messages
         WHERE task_id = ?1
           AND sender = 'master'
           AND recipient = ?2
           AND message_type = 'correction'
           AND status = 'pending'
         ORDER BY rowid"
    ).map_err(|error| error.to_string())?;

    let rows = statement.query_map(
        rusqlite::params![task_id, agent_id],
        |row| row.get::<_, String>(0),
    ).map_err(|error| error.to_string())?;

    let mut corrections = Vec::new();

    for row in rows {
        let content = row
            .map_err(|error| error.to_string())?;

        let correction: CorrectionRequest =
            serde_json::from_str(&content)
                .map_err(|error| {
                    format!("Invalid correction request: {error}")
                })?;

        corrections.push(correction);
    }

    Ok(corrections)
}

/// Ensure corrected work contains all previously required files.
pub fn validate_correction_artifacts(
    corrections: &[CorrectionRequest],
    artifacts: &[super::artifacts::WrittenArtifact],
) -> Result<(), String> {

    for correction in corrections {
        for filename in &correction.expected_filenames {
            if !artifacts.iter().any(
                |artifact| artifact.filename == *filename
            ) {
                return Err(format!(
                    "Corrected execution is missing required artifact: {}",
                    filename
                ));
            }
        }
    }

    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn communication_buffer_test() {
        let mut conn = Connection::open_in_memory().unwrap();

        conn.execute_batch(
            "CREATE TABLE messages (
                id TEXT PRIMARY KEY,
                task_id TEXT NOT NULL,
                sender TEXT NOT NULL,
                recipient TEXT NOT NULL,
                content TEXT NOT NULL,
                message_type TEXT NOT NULL,
                priority TEXT NOT NULL,
                status TEXT NOT NULL
            );"
        ).unwrap();

        let response = AgentResponse {
            summary: "Static verification completed".to_string(),

            artifacts: vec![],

            blockers: vec![
                "Required source file is missing".to_string()
            ],

            recommendations: vec![
                "Remove unused import sys".to_string()
            ],
        };

        let tx = conn.transaction().unwrap();

        persist_agent_messages(
            &tx,
            "test-task",
            "sentinel",
            &response,
        ).unwrap();

        tx.commit().unwrap();

        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages
             WHERE sender = 'sentinel'
               AND recipient = 'master'
               AND status = 'pending'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(count, 2);

        let priority: String = conn.query_row(
            "SELECT priority FROM messages
             WHERE message_type = 'blocker'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(priority, "high");

        let priority: String = conn.query_row(
            "SELECT priority FROM messages
             WHERE message_type = 'recommendation'",
            [],
            |row| row.get(0),
        ).unwrap();

        assert_eq!(priority, "low");

        println!("PASS: Communication persistence validated");
    }
}


