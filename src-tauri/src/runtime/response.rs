use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GeneratedArtifact {
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AgentResponse {
    pub summary: String,
    pub artifacts: Vec<GeneratedArtifact>,
    pub blockers: Vec<String>,
    pub recommendations: Vec<String>,
}

pub fn parse_agent_response(
    raw_response: &str,
) -> Result<AgentResponse, String> {

    let trimmed = raw_response.trim();

    // Accept plain JSON or a single Markdown JSON block.
    let json_text = if let Some(inner) =
        trimmed.strip_prefix("```json")
    {
        inner
            .trim()
            .strip_suffix("```")
            .ok_or("Incomplete JSON code block")?
            .trim()
    } else {
        trimmed
    };

    // Deserialize the response into our defined structure.
    let response: AgentResponse =
        serde_json::from_str(json_text)
            .map_err(|error| {
                format!("Invalid agent response: {}", error)
            })?;

    // Validate the required summary.
    if response.summary.trim().is_empty() {
        return Err(
            "Agent response summary cannot be empty".to_string()
        );
    }

    Ok(response)
}

/// JSON schema for structured agent generation.
pub fn agent_response_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "summary": {
                "type": "string"
            },
            "artifacts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "filename": {
                            "type": "string"
                        },
                        "content": {
                            "type": "string"
                        }
                    },
                    "required": [
                        "filename",
                        "content"
                    ]
                }
            },
            "blockers": {
                "type": "array",
                "items": {
                    "type": "string"
                }
            },
            "recommendations": {
                "type": "array",
                "items": {
                    "type": "string"
                }
            }
        },
        "required": [
            "summary",
            "artifacts",
            "blockers",
            "recommendations"
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_parser_test() {

        let raw = r#"
        {
            "summary": "Calculator requirements prepared",
            "artifacts": [
                {
                    "filename": "requirements.md",
                    "content": "Support addition and subtraction."
                }
            ],
            "blockers": [],
            "recommendations": [
                "Assign implementation to Forge"
            ]
        }
        "#;

        let response = parse_agent_response(raw)
            .expect("Response parsing failed");

        assert_eq!(
            response.summary,
            "Calculator requirements prepared"
        );

        assert_eq!(response.artifacts.len(), 1);

        assert_eq!(
            response.artifacts[0].filename,
            "requirements.md"
        );

        assert!(response.blockers.is_empty());
        assert_eq!(response.recommendations.len(), 1);

        // Verify Markdown-wrapped JSON handling.
        let fenced = format!("```json\n{}\n```", raw);

        assert!(parse_agent_response(&fenced).is_ok());

        // Verify malformed response handling.
        assert!(
            parse_agent_response("Invalid JSON").is_err()
        );

        assert!(
            parse_agent_response("{}").is_err()
        );

        println!("\n===== RESPONSE PARSER TEST =====");

        println!(
            "{}",
            serde_json::to_string_pretty(&response).unwrap()
        );

        println!("================================\n");
        println!("PASS: Structured response verified");
        println!("PASS: Invalid responses rejected");
    }
}

