use std::path::Path;

use super::response::{
    parse_agent_response,
    AgentResponse,
};

use super::artifacts::{
    write_artifacts,
    WrittenArtifact,
};

use rusqlite::Connection;

use super::context::{
    retrieve_task_context,
    TaskExecutionContext,
};

use super::instructions::build_agent_instructions;

use crate::providers::gemini::{
    generate_content,
    GeminiResponse,
};

// Prepared information required for execution.
#[derive(Debug)]
pub struct PreparedTask {
    pub context: TaskExecutionContext,
    pub instructions: String,
}

// Result returned after AI execution.
#[derive(Debug)]
pub struct AgentExecutionResult {
    pub task_id: String,
    pub agent_id: String,
    pub agent_name: String,
    pub response: GeminiResponse,
}

// Stage 1: Retrieve and prepare the assigned task.
pub fn prepare_task(
    connection: &Connection,
    task_id: &str,
) -> Result<PreparedTask, String> {

    let context = retrieve_task_context(
        connection,
        task_id,
    )?;

    let instructions =
        build_agent_instructions(&context)?;

    Ok(PreparedTask {
        context,
        instructions,
    })
}

// Stage 2: Execute the prepared task through Gemini.
pub async fn execute_prepared_task(
    prepared: PreparedTask,
) -> Result<AgentExecutionResult, String> {

    let response = generate_content(
        &prepared.instructions
    )
    .await
    .map_err(|error| {
        format!(
            "Agent '{}' failed to execute task '{}': {}",
            prepared.context.agent_name,
            prepared.context.task_id,
            error
        )
    })?;

    Ok(AgentExecutionResult {
        task_id: prepared.context.task_id,
        agent_id: prepared.context.agent_id,
        agent_name: prepared.context.agent_name,
        response,
    })
}

#[derive(Debug)]
pub struct ProcessedAgentResult {
    pub response: AgentResponse,
    pub artifacts: Vec<WrittenArtifact>,
}

pub fn process_execution_result(
    result: &AgentExecutionResult,
    workspace: &Path,
    execution_id: &str,
) -> Result<ProcessedAgentResult, String> {

    // 1. Parse the actual AI response.
    let response = parse_agent_response(
        &result.response.text
    )?;

    // 2. Write the generated artifacts.
    let artifacts = write_artifacts(
        workspace,
        execution_id,
        &response,
    )?;

    // 3. Return the processed result.
    Ok(ProcessedAgentResult {
        response,
        artifacts,
    })
}





#[cfg(test)]
mod tests {
    use super::*;
    use crate::database;
    use std::path::Path;

    #[test]
    #[ignore = "Requires Gemini API credentials and internet"]
    fn agent_execution_test() {

        let conn = database::init_db(
            Path::new(":memory:")
        ).expect("Database initialization failed");

        // Create the main objective.
        conn.execute(
            "INSERT INTO tasks
                (id, title, description, task_type)
            VALUES
                ('OBJ-001',
                 'Develop Python Calculator',
                 'Create exactly one artifact named requirements.md.
                Include five functional requirements for a basic
                Python calculator in the file content.
                Include IDEA_RUNTIME_OK in your response summary.',
                 'objective')",
            [],
        ).unwrap();

        // Assign a planning task to Atlas.
        conn.execute(
            "INSERT INTO tasks
                (id, title, description, task_type,
                 parent_task_id, assigned_agent_id, status)
            VALUES
                ('TASK-001',
                 'Prepare calculator requirements',
                 'List five functional requirements for a
                  basic Python calculator. Include the marker
                  IDEA_RUNTIME_OK in your task result.',
                 'subtask',
                 'OBJ-001',
                 'atlas',
                 'assigned')",
            [],
        ).unwrap();

        // Prepare Atlas's assigned task.
        let prepared = prepare_task(
            &conn,
            "TASK-001"
        ).expect("Task preparation failed");

        // Release the database before executing the API request.
        drop(conn);

        println!("\n===== AGENT EXECUTION STARTED =====");
        println!("Agent: {}", prepared.context.agent_name);
        println!("Task: {}", prepared.context.task_title);

        // Execute a genuine AI request.
        let result = tauri::async_runtime::block_on(
            execute_prepared_task(prepared)
        ).expect("Agent execution failed");

        println!("\n===== AGENT EXECUTION RESULT =====");

        println!("Agent: {}", result.agent_name);
        println!("Agent ID: {}", result.agent_id);
        println!("Task ID: {}", result.task_id);
        println!("Model: {}", result.response.model_id);

        println!("\nResponse:\n{}", result.response.text);

        println!(
            "\nInput tokens: {:?}",
            result.response.input_tokens
        );

        println!(
            "Output tokens: {:?}",
            result.response.output_tokens
        );

        println!(
            "Thinking tokens: {:?}",
            result.response.thinking_tokens
        );

        println!(
            "Latency: {} ms",
            result.response.latency_ms
        );

        assert_eq!(result.agent_id, "atlas");
        assert_eq!(result.task_id, "TASK-001");
        assert!(!result.response.text.trim().is_empty());

        assert!(
            result.response.text.contains("IDEA_RUNTIME_OK")
        );

        println!("\nPASS: Agent task execution verified");


        // Verify integrated response processing.
        let workspace = tempfile::tempdir()
            .expect("Failed to create temporary workspace");

        let processed = process_execution_result(
            &result,
            workspace.path(),
            "execution-001",
        ).expect("Execution result processing failed");

        // Verify the structured response.
        assert!(
            processed.response.summary.contains("IDEA_RUNTIME_OK")
        );

        assert!(processed.response.blockers.is_empty());
        assert_eq!(processed.response.artifacts.len(), 1);

        // Verify generated artifact metadata.
        assert_eq!(processed.artifacts.len(), 1);

        let artifact = &processed.artifacts[0];

        assert_eq!(artifact.filename, "requirements.md");
        assert!(artifact.path.is_file());

        // Verify the physical file content.
        let content = std::fs::read_to_string(&artifact.path)
            .expect("Failed to read generated artifact");

        assert!(!content.trim().is_empty());

        assert_eq!(
            content,
            processed.response.artifacts[0].content
        );

        assert_eq!(
            artifact.size_bytes,
            content.len()
        );

        // Display verification results.
        println!("\n===== PROCESSED AGENT RESULT =====");

        println!("Summary: {}", processed.response.summary);
        println!("Artifact: {}", artifact.filename);
        println!("Path: {:?}", artifact.path);
        println!("Size: {} bytes", artifact.size_bytes);
        println!("\nContent:\n{}", content);

        println!("\nPASS: Structured response parsed");
        println!("PASS: Physical artifact created");
        println!("PASS: Artifact content verified");
        println!("PASS: Artifact metadata verified");
        println!("PASS: Integrated result processing verified");

    }
}
