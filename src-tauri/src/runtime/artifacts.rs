use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use super::response::AgentResponse;

#[derive(Debug)]
pub struct WrittenArtifact {
    pub filename: String,
    pub path: PathBuf,
    pub size_bytes: usize,
}

// Validate a safe, portable filename.
fn validate_filename(filename: &str) -> bool {

    if filename.is_empty()
        || filename.len() > 128
        || filename.starts_with('.')
        || filename.ends_with('.')
        || filename.contains("..")
        || !filename.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || c == '-'
                || c == '_'
                || c == '.'
        })
    {
        return false;
    }

    let stem = filename
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();

    // Reject reserved Windows device names.
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
        | "COM1" | "COM2" | "COM3"
        | "COM4" | "COM5" | "COM6"
        | "COM7" | "COM8" | "COM9"
        | "LPT1" | "LPT2" | "LPT3"
        | "LPT4" | "LPT5" | "LPT6"
        | "LPT7" | "LPT8" | "LPT9"
    ) {
        return false;
    }

    // Restrict file types for the calculator MVP.
    let extension = Path::new(filename)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    matches!(
        extension.as_str(),
        "py" | "md" | "json" | "txt"
    )
}

pub fn write_artifacts(
    workspace: &Path,
    execution_id: &str,
    response: &AgentResponse,
) -> Result<Vec<WrittenArtifact>, String> {

    // 1. Validate execution directory name.
    if execution_id.is_empty()
        || execution_id.len() > 100
        || !execution_id.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || c == '-'
                || c == '_'
        })
    {
        return Err("Invalid execution ID".to_string());
    }

    // 2. Prevent excessively large artifact batches.
    if response.artifacts.len() > 16 {
        return Err("Too many generated artifacts".to_string());
    }

    let mut filenames = HashSet::new();

    // 3. Validate all artifacts before writing.
    for artifact in &response.artifacts {

        if !validate_filename(&artifact.filename) {
            return Err(format!(
                "Unsafe artifact filename: {}",
                artifact.filename
            ));
        }

        if !filenames.insert(
            artifact.filename.to_ascii_lowercase()
        ) {
            return Err("Duplicate artifact filename".to_string());
        }

        if artifact.content.len() > 1024 * 1024 {
            return Err(format!(
                "Artifact exceeds size limit: {}",
                artifact.filename
            ));
        }
    }

    if response.artifacts.is_empty() {
        return Ok(Vec::new());
    }

    // 4. Create an isolated execution directory.
    fs::create_dir_all(workspace)
        .map_err(|e| e.to_string())?;

    let execution_dir = workspace.join(execution_id);

    fs::create_dir(&execution_dir)
        .map_err(|e| {
            format!("Execution directory creation failed: {}", e)
        })?;

    // Write artifacts and capture any filesystem failure.
    let write_result = (|| -> Result<Vec<WrittenArtifact>, String> {

        let mut written = Vec::new();

        for artifact in &response.artifacts {

            let path = execution_dir.join(&artifact.filename);

            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|error| error.to_string())?;

            file.write_all(artifact.content.as_bytes())
                .map_err(|error| error.to_string())?;

            written.push(WrittenArtifact {
                filename: artifact.filename.clone(),
                path,
                size_bytes: artifact.content.len(),
            });
        }

        Ok(written)
    })();

    // Remove partially written files if writing fails.
    // This directory was created exclusively by this invocation.
    match write_result {
        Ok(written) => Ok(written),

        Err(error) => {
            if let Err(cleanup_error) =
                fs::remove_dir_all(&execution_dir)
            {
                return Err(format!(
                    "Artifact writing failed: {error}; \
                 cleanup also failed: {cleanup_error}"
                ));
            }

            Err(error)
        }
    }
}


/// Remove files belonging to an unsuccessful execution.
///
/// Only call this for artifacts created by the current execution,
/// after its failure has been durably recorded.
pub fn discard_written_artifacts(
    workspace: &Path,
    execution_id: &str,
    artifacts: &[WrittenArtifact],
) -> Result<(), String> {

    // Validate the runtime-generated execution ID.
    if execution_id.len() != 32
        || !execution_id.bytes().all(|byte| {
        byte.is_ascii_hexdigit()
    })
    {
        return Err("Invalid execution ID".to_string());
    }

    if !workspace.is_absolute() {
        return Err("Workspace must be absolute".to_string());
    }

    if artifacts.is_empty() {
        return Ok(());
    }

    let execution_dir = workspace.join(execution_id);

    // Ensure every artifact belongs to this execution.
    for artifact in artifacts {
        if !validate_filename(&artifact.filename)
            || artifact.path != execution_dir.join(&artifact.filename)
        {
            return Err(
                "Artifact ownership validation failed".to_string()
            );
        }
    }

    // Remove only this execution's directory.
    match fs::remove_dir_all(&execution_dir) {
        Ok(()) => Ok(()),

        Err(error)
        if error.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(())
            }

        Err(error) => {
            Err(format!("Artifact cleanup failed: {error}"))
        }
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::response::GeneratedArtifact;

    #[test]
    fn artifact_writer_test() {

        let temp = tempfile::tempdir().unwrap();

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

        let result = write_artifacts(
            temp.path(),
            "execution-001",
            &response
        ).expect("Artifact creation failed");

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].filename, "calculator.py");
        assert!(result[0].path.exists());

        let content = fs::read_to_string(
            &result[0].path
        ).unwrap();

        assert_eq!(
            content,
            response.artifacts[0].content
        );

        println!("PASS: Physical file created");
        println!("File: {}", result[0].filename);
        println!("Size: {} bytes", result[0].size_bytes);
        println!("Content:\n{}", content);

        // Verify overwrite protection.
        assert!(
            write_artifacts(
                temp.path(),
                "execution-001",
                &response
            ).is_err()
        );

        println!("PASS: Overwriting prevented");

        // Verify path traversal protection.
        assert!(!validate_filename("../secret.txt"));
        assert!(!validate_filename("CON.txt"));
        assert!(!validate_filename("folder/file.py"));

        println!("PASS: Unsafe filenames rejected");
        println!("PASS: Artifact writer verified");
    }
}


