mod database;
mod providers;
mod runtime;
mod orchestrator;

mod scheduler;

mod verification;


use std::path::Path;
use providers::gemini::load_config;
use runtime::executor::{
    initialize_execution,
    execute_prepared_task_with_config,
    process_execution_result,
    finalize_successful_execution,
    finalize_failed_execution,
};
use runtime::artifacts::{
    WrittenArtifact,
    discard_written_artifacts,
};
use rusqlite::Connection;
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


#[derive(Serialize)]
struct Task {
    id: String,
    title: String,
    description: Option<String>,
    task_type: String,
    parent_task_id: Option<String>,
    status: String,
    assigned_agent_id: Option<String>,
    created_at: String,
    updated_at: String,
}


#[derive(Serialize)]
struct TaskDependency {
    task_id: String,
    depends_on_task_id: String,
}




#[tauri::command]
fn create_task(
    title: String,
    description: Option<String>,
    task_type: String,
    parent_task_id: Option<String>,
    db: State<'_, Mutex<rusqlite::Connection>>,
) -> Result<Task, String> {

    // 1. Validate the title.
    let title = title.trim();

    if title.is_empty() {
        return Err("Task title cannot be empty.".to_string());
    }

    // 2. Validate the task type.
    if task_type != "objective" && task_type != "subtask" {
        return Err("Invalid task type.".to_string());
    }

    // 3. Validate the parent relationship.
    if task_type == "objective" && parent_task_id.is_some() {
        return Err("An objective cannot have a parent task.".to_string());
    }

    if task_type == "subtask" && parent_task_id.is_none() {
        return Err("A subtask must have a parent objective.".to_string());
    }

    // 4. Access the database.
    let connection = db.lock().map_err(|e| e.to_string())?;

    // 5. Verify that the parent exists and is an objective.
    if let Some(parent_id) = &parent_task_id {
        let parent_is_valid: bool = connection
            .query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM tasks
                    WHERE id = ?1 AND task_type = 'objective'
                )",
                [parent_id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;

        if !parent_is_valid {
            return Err(
                "Parent task does not exist or is not an objective.".to_string()
            );
        }
    }

    // 6. Generate a unique task ID.
    let task_id: String = connection
        .query_row(
            "SELECT lower(hex(randomblob(16)))",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;

    // 7. Insert the task into SQLite.
    connection
        .execute(
            "INSERT INTO tasks
            (id, title, description, task_type, parent_task_id)
            VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                task_id,
                title,
                description,
                task_type,
                parent_task_id
            ],
        )
        .map_err(|e| e.to_string())?;

    // 8. Retrieve and return the newly created task.
    let task = connection
        .query_row(
            "SELECT id, title, description, task_type,
                    parent_task_id, status, assigned_agent_id,
                    created_at, updated_at
             FROM tasks WHERE id = ?1",
            [&task_id],
            |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    task_type: row.get(3)?,
                    parent_task_id: row.get(4)?,
                    status: row.get(5)?,
                    assigned_agent_id: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        )
        .map_err(|e| e.to_string())?;

    Ok(task)
}


#[tauri::command]
fn get_tasks(
    db: State<'_, Mutex<rusqlite::Connection>>,
) -> Result<Vec<Task>, String> {

    // 1. Access the database.
    let connection = db.lock().map_err(|e| e.to_string())?;

    // 2. Prepare the task retrieval query.
    let mut statement = connection
        .prepare(
            "SELECT id, title, description, task_type,
                    parent_task_id, status, assigned_agent_id,
                    created_at, updated_at
             FROM tasks
             ORDER BY created_at ASC, id ASC"
        )
        .map_err(|e| e.to_string())?;

    // 3. Retrieve all task records.
    let tasks = statement
        .query_map([], |row| {
            Ok(Task {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                task_type: row.get(3)?,
                parent_task_id: row.get(4)?,
                status: row.get(5)?,
                assigned_agent_id: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<Task>, _>>()
        .map_err(|e| e.to_string())?;

    // 4. Return the retrieved tasks.
    Ok(tasks)
}



#[tauri::command]
fn update_task_status(
    task_id: String,
    new_status: String,
    db: State<'_, Mutex<Connection>>,
) -> Result<Task, String> {
    let conn = db
        .lock()
        .map_err(|error| format!("Database lock error: {error}"))?;

    // 1. Retrieve the current task information.
    let (current_status, task_type, assigned_agent_id): (
        String,
        String,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT status, task_type, assigned_agent_id
             FROM tasks
             WHERE id = ?1",
            [&task_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|error| format!("Task not found: {error}"))?;

    // 2. Validate the requested transition.
    let allowed = match current_status.as_str() {
        "created" => ["analyzed", "cancelled"].contains(&new_status.as_str()),
        "analyzed" => ["assigned", "cancelled", "failed"].contains(&new_status.as_str()),
        "assigned" => ["running", "cancelled", "failed"].contains(&new_status.as_str()),
        "running" => ["verifying", "failed", "cancelled"].contains(&new_status.as_str()),
        "verifying" => ["completed", "running", "failed"].contains(&new_status.as_str()),
        "failed" => ["assigned", "cancelled"].contains(&new_status.as_str()),
        "completed" | "cancelled" => false,
        _ => false,
    };



    // Prevent manual changes while an execution is active.
    let active_execution: bool = conn.query_row(
        "SELECT EXISTS(
        SELECT 1 FROM executions
        WHERE task_id = ?1
          AND status = 'running'
    )",
        [&task_id],
        |row| row.get(0),
    ).map_err(|error| error.to_string())?;

    if active_execution {
        return Err(
            "Cannot manually change a task during active execution."
                .to_string()
        );
    }

    // Subtasks must be started through the Agent Runtime.
    if task_type == "subtask" && new_status == "running" {
        return Err(
            "Use the Agent Runtime to execute this subtask."
                .to_string()
        );
    }


    if !allowed {
        return Err(format!(
            "Invalid task status transition: {current_status} -> {new_status}"
        ));
    }

    // 3. A subtask must have an assigned agent before execution.
    if new_status == "running"
        && task_type == "subtask"
        && assigned_agent_id.is_none()
    {
        return Err("Cannot start an unassigned subtask.".to_string());
    }

    // 4. All prerequisite tasks must be completed before execution.
    if new_status == "running" {
        let incomplete_dependencies: i64 = conn
            .query_row(
                "SELECT COUNT(*)
                 FROM task_dependencies td
                 JOIN tasks prerequisite
                   ON prerequisite.id = td.depends_on_task_id
                 WHERE td.task_id = ?1
                   AND prerequisite.status != 'completed'",
                [&task_id],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;

        if incomplete_dependencies > 0 {
            return Err(format!(
                "Cannot start this task: {incomplete_dependencies} prerequisite task(s) are not completed."
            ));
        }
    }

    // 5. Update the status.
    conn.execute(
        "UPDATE tasks
         SET status = ?1,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?2",
        rusqlite::params![new_status, task_id],
    )
    .map_err(|error| format!("Failed to update task status: {error}"))?;

    // 6. Retrieve the updated task.
    let updated_task = conn
        .query_row(
            "SELECT id, title, description, task_type, parent_task_id,
                    status, assigned_agent_id, created_at, updated_at
             FROM tasks
             WHERE id = ?1",
            [&task_id],
            |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    task_type: row.get(3)?,
                    parent_task_id: row.get(4)?,
                    status: row.get(5)?,
                    assigned_agent_id: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        )
        .map_err(|error| format!("Failed to retrieve updated task: {error}"))?;

    Ok(updated_task)
}







#[tauri::command]
fn assign_task(
    task_id: String,
    agent_id: String,
    db: State<Mutex<Connection>>,
) -> Result<Task, String> {
    let conn = db
        .lock()
        .map_err(|error| format!("Database lock error: {error}"))?;

    // 1. Check that the task exists and retrieve its type and status.
    let (task_type, task_status): (String, String) = conn
        .query_row(
            "SELECT task_type, status FROM tasks WHERE id = ?1",
            [&task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| format!("Could not find task: {error}"))?;

    // 2. Only subtasks can be assigned to agents.
    if task_type != "subtask" {
        return Err("Only subtasks can be assigned to agents.".to_string());
    }

    // 3. Only tasks that have not started execution can be assigned.
    if !["created", "analyzed", "assigned"].contains(&task_status.as_str()) {
        return Err(format!(
            "This task cannot be assigned because its status is '{task_status}'."
        ));
    }

    // 4. Check that the selected agent exists and is active.
    let agent_status: String = conn
        .query_row(
            "SELECT status FROM agents WHERE id = ?1",
            [&agent_id],
            |row| row.get(0),
        )
        .map_err(|error| format!("Could not find agent: {error}"))?;

    if agent_status != "active" {
        return Err("The selected agent is not active.".to_string());
    }

    // 5. Save the assignment and update the task status.
    conn.execute(
        "UPDATE tasks
         SET assigned_agent_id = ?1,
             status = 'assigned',
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?2",
        [&agent_id, &task_id],
    )
    .map_err(|error| format!("Failed to assign task: {error}"))?;

    // 6. Return the updated task.
    let updated_task = conn
        .query_row(
            "SELECT id, title, description, task_type, parent_task_id,
                    status, assigned_agent_id, created_at, updated_at
             FROM tasks
             WHERE id = ?1",
            [&task_id],
            |row| {
                Ok(Task {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    description: row.get(2)?,
                    task_type: row.get(3)?,
                    parent_task_id: row.get(4)?,
                    status: row.get(5)?,
                    assigned_agent_id: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        )
        .map_err(|error| format!("Failed to retrieve updated task: {error}"))?;

    Ok(updated_task)
}




#[tauri::command]
fn add_task_dependency(
    task_id: String,
    depends_on_task_id: String,
    db: State<Mutex<Connection>>,
) -> Result<TaskDependency, String> {
    let conn = db
        .lock()
        .map_err(|error| format!("Database lock error: {error}"))?;

    // 1. A task cannot depend on itself.
    if task_id == depends_on_task_id {
        return Err("A task cannot depend on itself.".to_string());
    }

    // 2. Retrieve the task that will depend on another task.
    let (task_type, parent_id): (String, Option<String>) = conn
        .query_row(
            "SELECT task_type, parent_task_id FROM tasks WHERE id = ?1",
            [&task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| format!("Dependent task not found: {error}"))?;

    // 3. Retrieve the prerequisite task.
    let (prerequisite_type, prerequisite_parent): (String, Option<String>) = conn
        .query_row(
            "SELECT task_type, parent_task_id FROM tasks WHERE id = ?1",
            [&depends_on_task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|error| format!("Prerequisite task not found: {error}"))?;

    // 4. Only subtasks can have dependencies.
    if task_type != "subtask" || prerequisite_type != "subtask" {
        return Err("Dependencies can only be created between subtasks.".to_string());
    }

    // 5. Both subtasks must belong to the same objective.
    if parent_id.is_none() || parent_id != prerequisite_parent {
        return Err(
            "Both subtasks must belong to the same objective.".to_string()
        );
    }

    // 6. Prevent circular dependencies.
    let creates_cycle: bool = conn
        .query_row(
            "WITH RECURSIVE dependency_chain(task_id) AS (
                SELECT ?1
                UNION
                SELECT td.depends_on_task_id
                FROM task_dependencies td
                JOIN dependency_chain dc
                  ON td.task_id = dc.task_id
             )
             SELECT EXISTS(
                SELECT 1 FROM dependency_chain WHERE task_id = ?2
             )",
            rusqlite::params![depends_on_task_id, task_id],
            |row| row.get(0),
        )
        .map_err(|error| format!("Dependency validation failed: {error}"))?;

    if creates_cycle {
        return Err("This dependency would create a circular dependency.".to_string());
    }

    // 7. Save the dependency.
    conn.execute(
        "INSERT INTO task_dependencies (task_id, depends_on_task_id)
         VALUES (?1, ?2)",
        rusqlite::params![task_id, depends_on_task_id],
    )
    .map_err(|error| format!("Failed to create dependency: {error}"))?;

    Ok(TaskDependency {
        task_id,
        depends_on_task_id,
    })
}




#[tauri::command]
fn get_task_dependencies(
    db: State<Mutex<Connection>>,
) -> Result<Vec<TaskDependency>, String> {
    let conn = db
        .lock()
        .map_err(|error| format!("Database lock error: {error}"))?;

    let mut statement = conn
        .prepare(
            "SELECT task_id, depends_on_task_id
             FROM task_dependencies
             ORDER BY task_id"
        )
        .map_err(|error| format!("Failed to prepare dependency query: {error}"))?;

    let dependencies = statement
        .query_map([], |row| {
            Ok(TaskDependency {
                task_id: row.get(0)?,
                depends_on_task_id: row.get(1)?,
            })
        })
        .map_err(|error| format!("Failed to retrieve dependencies: {error}"))?
        .collect::<Result<Vec<TaskDependency>, _>>()
        .map_err(|error| format!("Failed to read dependency records: {error}"))?;

    Ok(dependencies)
}



#[derive(Serialize)]
struct AgentTaskExecutionOutput {
    execution_id: String,
    task_id: String,
    agent_id: String,
    model_id: String,
    summary: String,
    artifact_ids: Vec<String>,
    recommendations: Vec<String>,
    task_status: String,
}


/// Persist an execution failure and discard unsuccessful artifacts.
fn record_runtime_failure(
    db: &Mutex<Connection>,
    execution_id: &str,
    workspace: &Path,
    error_message: &str,
    artifacts: &[WrittenArtifact],
    processed: Option<&runtime::executor::ProcessedAgentResult>,
) -> String {
    // Persist the failure before removing physical files.
    let persistence_result = match db.lock() {
        Ok(mut connection) => {
            match processed {
                Some(processed) => {
                    runtime::executor::finalize_failed_execution_with_response(
                        &mut connection,
                        execution_id,
                        error_message,
                        Some(&processed.response),
                    )
                }

                None => finalize_failed_execution(
                    &mut connection,
                    execution_id,
                    error_message,
                ),
            }
        }

        Err(_) => Err(
            "Database lock unavailable".to_string()
        ),
    };

    if let Err(error) = persistence_result {
        return format!(
            "Execution {execution_id} requires recovery: \
            {error_message}; persistence error: {error}"
        );
    }

    // Database lock released before filesystem cleanup.
    if let Err(error) = discard_written_artifacts(
        workspace,
        execution_id,
        artifacts,
    ) {
        return format!(
            "Execution {execution_id} failed: \
            {error_message}; cleanup error: {error}"
        );
    }

    format!(
        "Execution {execution_id} failed: {error_message}"
    )
}


#[tauri::command]
async fn execute_agent_task(
    task_id: String,
    app: tauri::AppHandle,
    db: State<'_, Mutex<Connection>>,
) -> Result<AgentTaskExecutionOutput, String> {

    // 1. Load provider configuration.
    let config = load_config()?;

    // 2. Determine artifact workspace.
    let workspace = app.path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("artifacts");

    if !workspace.is_absolute() {
        return Err(
            "Invalid artifact workspace".to_string()
        );
    }

    // 3. Initialize execution.
    let (execution_id, prepared) = {
        let mut connection = db.lock()
            .map_err(|_| {
                "Database lock unavailable".to_string()
            })?;

        runtime::executor::initialize_execution_with_workspace(
            &mut connection,
            &task_id,
            config.model_id(),
            &workspace,
        )?
    };

    // 4. Execute the assigned agent.
    let result = match execute_prepared_task_with_config(
        prepared,
        &config,
    ).await {
        Ok(result) => result,

        Err(error) => {
            return Err(record_runtime_failure(
                db.inner(),
                &execution_id,
                &workspace,
                &error,
                &[],
                None,
            ));
        }
    };

    // 5. Process the structured response.
    let processed = match process_execution_result(
        &result,
        &workspace,
        &execution_id,
    ) {
        Ok(processed) => processed,

        Err(error) => {
            let message = format!(
                "Agent response processing failed: {}",
                error
            );

            eprintln!("[IDEA RUNTIME] {}", message);

            return Err(record_runtime_failure(
                db.inner(),
                &execution_id,
                &workspace,
                &message,
                &[],
                None,
            ));
        }
    };

    // 6. Persist unresolved blockers.
    if !processed.response.blockers.is_empty() {
        return Err(record_runtime_failure(
            db.inner(),
            &execution_id,
            &workspace,
            "Agent reported unresolved blockers",
            &processed.artifacts,
            Some(&processed),
        ));
    }

    // 7. Atomically finalize successful execution.
    let finalization = {
        match db.lock() {
            Ok(mut connection) => {
                finalize_successful_execution(
                    &mut connection,
                    &execution_id,
                    &result,
                    &processed,
                )
            }

            Err(_) => Err(
                "Database lock unavailable".to_string()
            ),
        }
    };

    let artifact_ids = match finalization {
        Ok(ids) => ids,

        Err(error) => {
            let message = format!(
                "Execution finalization failed: {}",
                error
            );

            return Err(record_runtime_failure(
                db.inner(),
                &execution_id,
                &workspace,
                &message,
                &processed.artifacts,
                None,
            ));
        }
    };

    // 8. Return the completed execution result.
    Ok(AgentTaskExecutionOutput {
        execution_id,
        task_id: result.task_id,
        agent_id: result.agent_id,
        model_id: result.response.model_id,
        summary: processed.response.summary,
        artifact_ids,
        recommendations: processed.response.recommendations,
        task_status: "verifying".to_string(),
    })
}


#[tauri::command]
async fn plan_objective(
    task_id: String,
    db: tauri::State<'_, std::sync::Mutex<rusqlite::Connection>>,
) -> Result<Vec<orchestrator::PersistedSubtask>, String> {
    // 1. Load the objective from SQLite.
    let objective = {
        let conn = db.lock()
            .map_err(|_| "Database lock failed".to_string())?;

        orchestrator::load_objective_for_planning(
            &conn,
            &task_id,
        )?
    };

    // 2. Generate the execution plan without holding
    // the database lock during the API request.
    let plan = orchestrator::generate_objective_plan(
        &objective.title,
        objective.description.as_deref().unwrap_or(""),
    ).await?;

    // 3. Persist the complete execution plan.
    let mut conn = db.lock()
        .map_err(|_| "Database lock failed".to_string())?;

    orchestrator::persist_objective_plan(
        &mut conn,
        &objective,
        &plan,
    )
}

#[tauri::command]
async fn run_objective(
    task_id: String,
    app: tauri::AppHandle,
    db: State<'_, Mutex<Connection>>,
) -> Result<Vec<AgentTaskExecutionOutput>, String> {
    // 1. Claim the objective.
    {
        let conn = db.lock()
            .map_err(|_| "Database lock unavailable".to_string())?;

        scheduler::begin_objective(&conn, &task_id)?;
    }

    // 2. Execute subtasks in dependency order.
    let outcome: Result<Vec<AgentTaskExecutionOutput>, String> =
        async {
            let mut results = Vec::new();

            loop {
                let next_task = {
                    let conn = db.lock()
                        .map_err(|_| {
                            "Database lock unavailable".to_string()
                        })?;

                    scheduler::next_ready_task(
                        &conn,
                        &task_id,
                    )?
                };

                let Some(subtask_id) = next_task else {
                    break;
                };

                // Prevent unbounded execution.
                if results.len() >= 12 {
                    return Err(
                        "Objective execution limit exceeded".to_string()
                    );
                }

                // Reuse the existing Agent Runtime.
                let result = execute_agent_task(
                    subtask_id.clone(),
                    app.clone(),
                    db.clone(),
                ).await?;

                // Release the completed deliverable for downstream use.
                {
                    let conn = db.lock()
                        .map_err(|_| {
                            "Database lock unavailable".to_string()
                        })?;

                    scheduler::release_subtask(
                        &conn,
                        &task_id,
                        &subtask_id,
                        &result.execution_id,
                    )?;
                }

                results.push(result);
            }

            // 3. All planned subtasks have completed.
            {
                let conn = db.lock()
                    .map_err(|_| {
                        "Database lock unavailable".to_string()
                    })?;

                scheduler::finish_objective(
                    &conn,
                    &task_id,
                )?;
            }

            Ok(results)
        }.await;

    // 4. Record objective failure when execution cannot continue.
    match outcome {
        Ok(results) => Ok(results),

        Err(error) => {
            let conn = db.lock()
                .map_err(|_| {
                    format!(
                        "{}; database unavailable to record failure",
                        error
                    )
                })?;

            scheduler::fail_objective(
                &conn,
                &task_id,
            ).map_err(|failure| {
                format!("{}; {}", error, failure)
            })?;

            Err(error)
        }
    }
}



#[tauri::command]
async fn verify_objective(
    task_id: String,
    app: tauri::AppHandle,
    db: State<'_, Mutex<Connection>>,
) -> Result<verification::ReviewOutcome, String> {

    let workspace = app.path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("artifacts");

    // 1. Load the verification snapshot.
    let input = {
        let conn = db.lock().map_err(|_| {
            "Database lock unavailable".to_string()
        })?;

        verification::load_review_input(
            &conn,
            &task_id,
            &workspace,
        )?
    };

    // 2. Request Master review without holding the database lock.
    let review = verification::generate_review(
        &input
    ).await?;

    // 3. Validate and persist the review decisions.
    let mut conn = db.lock().map_err(|_| {
        "Database lock unavailable".to_string()
    })?;

    verification::persist_review(
        &mut conn,
        &input,
        &review,
        &workspace,
    )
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
            get_task_columns,
            create_task,
            get_tasks,
            update_task_status,
            assign_task,
            add_task_dependency,
            get_task_dependencies,
            execute_agent_task,
            plan_objective,
            run_objective,
            verify_objective,
        ])

        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
