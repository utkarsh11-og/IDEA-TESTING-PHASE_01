use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct PrerequisiteTask {
    pub id: String,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct TaskExecutionContext {
    pub task_id: String,
    pub task_title: String,
    pub task_description: Option<String>,

    pub objective_id: String,
    pub objective_title: String,
    pub objective_description: Option<String>,

    pub agent_id: String,
    pub agent_name: String,
    pub agent_role: String,

    pub prerequisites: Vec<PrerequisiteTask>,
}

pub fn retrieve_task_context(
    connection: &Connection,
    task_id: &str,
) -> Result<TaskExecutionContext, String> {

    // 1. Retrieve the task, objective and assigned agent.
    let mut context = connection
        .query_row(
            "SELECT
                t.id,
                t.title,
                t.description,
                o.id,
                o.title,
                o.description,
                a.id,
                a.name,
                a.role
            FROM tasks t
            JOIN tasks o
                ON t.parent_task_id = o.id
            JOIN agents a
                ON t.assigned_agent_id = a.id
            WHERE t.id = ?1
                AND t.task_type = 'subtask'
                AND t.status = 'assigned'
                AND o.task_type = 'objective'
                AND a.status = 'active'",
            [task_id],
            |row| {
                Ok(TaskExecutionContext {
                    task_id: row.get(0)?,
                    task_title: row.get(1)?,
                    task_description: row.get(2)?,
                    objective_id: row.get(3)?,
                    objective_title: row.get(4)?,
                    objective_description: row.get(5)?,
                    agent_id: row.get(6)?,
                    agent_name: row.get(7)?,
                    agent_role: row.get(8)?,
                    prerequisites: Vec::new(),
                })
            },
        )
        .optional()
        .map_err(|e| {
            format!("Context retrieval failed: {}", e)
        })?
        .ok_or_else(|| {
            "Task not found or not ready for execution"
                .to_string()
        })?;

    // 2. Retrieve prerequisite tasks.
    let mut statement = connection
        .prepare(
            "SELECT
                t.id,
                t.title,
                t.status
            FROM task_dependencies td
            JOIN tasks t
                ON td.depends_on_task_id = t.id
            WHERE td.task_id = ?1",
        )
        .map_err(|e| e.to_string())?;

    let prerequisites = statement
        .query_map([task_id], |row| {
            Ok(PrerequisiteTask {
                id: row.get(0)?,
                title: row.get(1)?,
                status: row.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    // 3. Verify prerequisite completion.
    for task in &prerequisites {
        if task.status != "completed" {
            return Err(format!(
                "Prerequisite '{}' is not completed",
                task.title
            ));
        }
    }

    // 4. Assemble and return execution context.
    context.prerequisites = prerequisites;

    Ok(context)
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;
    use std::path::Path;

    #[test]
    fn runtime_context_test() {

        // 1. Initialize a temporary database.
        let conn = database::init_db(
            Path::new(":memory:")
        ).expect("Database initialization failed");

        // 2. Create a parent objective.
        conn.execute(
            "INSERT INTO tasks
                (id, title, description, task_type)
            VALUES
                (?1, ?2, ?3, 'objective')",
            [
                "OBJ-001",
                "Develop Python Calculator",
                "Create and verify a Python calculator"
            ],
        ).unwrap();

        // 3. Create Atlas's prerequisite task.
        conn.execute(
            "INSERT INTO tasks
                (id, title, task_type, parent_task_id,
                 assigned_agent_id, status)
            VALUES
                ('TASK-001', 'Prepare requirements',
                 'subtask', 'OBJ-001', 'atlas', 'assigned')",
            [],
        ).unwrap();

        // 4. Create Forge's implementation task.
        conn.execute(
            "INSERT INTO tasks
                (id, title, description, task_type,
                 parent_task_id, assigned_agent_id, status)
            VALUES
                ('TASK-002', 'Implement calculator',
                 'Build calculator using Python',
                 'subtask', 'OBJ-001', 'forge', 'assigned')",
            [],
        ).unwrap();

        // 5. Establish task dependency.
        conn.execute(
            "INSERT INTO task_dependencies
                (task_id, depends_on_task_id)
            VALUES ('TASK-002', 'TASK-001')",
            [],
        ).unwrap();

        // 6. Verify that incomplete prerequisites
        // prevent execution.
        let blocked = retrieve_task_context(
            &conn,
            "TASK-002"
        );

        assert!(blocked.is_err());

        println!("PASS: Incomplete prerequisite blocked");

        // 7. Simulate completion of Atlas's task.
        conn.execute(
            "UPDATE tasks
             SET status = 'completed'
             WHERE id = 'TASK-001'",
            [],
        ).unwrap();

        // 8. Retrieve Forge's execution context.
        let context = retrieve_task_context(
            &conn,
            "TASK-002"
        ).expect("Context retrieval failed");

        // 9. Verify retrieved information.
        assert_eq!(context.task_id, "TASK-002");
        assert_eq!(context.agent_id, "forge");
        assert_eq!(context.agent_name, "Forge");
        assert_eq!(context.objective_id, "OBJ-001");
        assert_eq!(context.prerequisites.len(), 1);

        assert_eq!(
            context.prerequisites[0].status,
            "completed"
        );

        println!("\n===== RUNTIME CONTEXT TEST =====");

        println!(
            "{}",
            serde_json::to_string_pretty(&context).unwrap()
        );

        println!("================================\n");

        // 10. Verify invalid task handling.
        assert!(
            retrieve_task_context(
                &conn,
                "NONEXISTENT"
            ).is_err()
        );

        println!("PASS: Invalid task rejected");
        println!("PASS: Runtime context verified");
    }
}




