use reqwest::Client;
use serde_json::{json, Value};
use std::env;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct GeminiResponse {
    pub text: String,
    pub model_id: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub thinking_tokens: Option<u64>,
    pub latency_ms: u64,
}
    /// Validated Gemini provider configuration.
    pub struct GeminiConfig {
    api_key: String,
    model_id: String,
}

impl GeminiConfig {
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    fn new(
        api_key: String,
        configured_model: String,
    ) -> Result<Self, String> {

        let model_id = configured_model
            .trim()
            .trim_start_matches("models/")
            .to_string();

        if api_key.trim().is_empty() {
            return Err("Gemini API key is empty".to_string());
        }

        if model_id.is_empty()
            || !model_id.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || c == '-'
                || c == '_'
                || c == '.'
        })
        {
            return Err("Invalid Gemini model ID".to_string());
        }

        Ok(Self {
            api_key,
            model_id,
        })
    }
}

/// Read configuration without modifying process environment variables.
pub fn load_config() -> Result<GeminiConfig, String> {

    // Environment variables take priority.
    let mut api_key = env::var("GEMINI_API_KEY").ok();
    let mut model = env::var("GEMINI_MODEL").ok();

    // Read the nearest .env file if configuration is missing.
    if api_key.is_none() || model.is_none() {
        if let Ok(entries) = dotenvy::dotenv_iter() {
            for entry in entries {
                let (key, value) = entry.map_err(|_| {
                    "Invalid .env configuration".to_string()
                })?;

                match key.as_str() {
                    "GEMINI_API_KEY" if api_key.is_none() => {
                        api_key = Some(value);
                    }
                    "GEMINI_MODEL" if model.is_none() => {
                        model = Some(value);
                    }
                    _ => {}
                }
            }
        }
    }

    // Preserve the existing development configuration fallback.
    #[cfg(debug_assertions)]
    {
        if api_key.is_none() || model.is_none() {
            let env_path = std::path::Path::new(
                env!("CARGO_MANIFEST_DIR")
            ).join(".env");

            if let Ok(entries) = dotenvy::from_path_iter(env_path) {
                for entry in entries {
                    let (key, value) = entry.map_err(|_| {
                        "Invalid development .env configuration"
                            .to_string()
                    })?;

                    match key.as_str() {
                        "GEMINI_API_KEY" if api_key.is_none() => {
                            api_key = Some(value);
                        }
                        "GEMINI_MODEL" if model.is_none() => {
                            model = Some(value);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    GeminiConfig::new(
        api_key.ok_or("GEMINI_API_KEY is missing")?,
        model.ok_or("GEMINI_MODEL is missing")?,
    )
}

/// Backward-compatible entry point.
pub async fn generate_content(
    prompt: &str,
) -> Result<GeminiResponse, String> {
    let config = load_config()?;

    generate_content_with_config(
        prompt,
        &config,
    ).await
}

/// Execute a request using an already validated configuration.
/// Generate a normal text response.
pub async fn generate_content_with_config(
    prompt: &str,
    config: &GeminiConfig,
) -> Result<GeminiResponse, String> {
    generate_content_inner(
        prompt,
        config,
        None,
    ).await
}

/// Generate a structured JSON response.
pub async fn generate_json_content_with_config(
    prompt: &str,
    config: &GeminiConfig,
    schema: Value,
) -> Result<GeminiResponse, String> {
    generate_content_inner(
        prompt,
        config,
        Some(schema),
    ).await
}

/// Shared Gemini request implementation.
async fn generate_content_inner(
    prompt: &str,
    config: &GeminiConfig,
    response_schema: Option<Value>,
) -> Result<GeminiResponse, String> {

    let api_key = &config.api_key;
    let model_id = config.model_id.clone();

    if prompt.trim().is_empty() {
        return Err("Prompt cannot be empty".to_string());
    }

    // 2. Construct the Gemini API endpoint.
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model_id
    );

    // 3. Prepare the request body.
    let mut request_body = json!({
    "contents": [
        {
            "role": "user",
            "parts": [
                {
                    "text": prompt
                }
            ]
        }
    ]
});

    // Enable structured output when a schema is supplied.
    if let Some(schema) = response_schema {
        request_body["generationConfig"] = json!({
        "responseMimeType": "application/json",
        "responseJsonSchema": schema
    });
    }

    // 4. Create the HTTP client.
    let client = Client::builder()
        .timeout(Duration::from_secs(240))
        .build()
        .map_err(|_| "Failed to initialize HTTP client".to_string())?;

    let start_time = Instant::now();

    // 5. Execute the API request.
    let response = client
        .post(&url)
        .header("x-goog-api-key", api_key.as_str())
        .json(&request_body)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "Gemini API request timed out".to_string()
            } else {
                "Gemini API connection failed".to_string()
            }
        })?;

    let status = response.status();

    if !status.is_success() {
    println!("\n===== API DIAGNOSTICS =====");
    println!("Requested model: {}", model_id);
    println!("Endpoint: {}", url);
    println!("HTTP status: {}", status);
    println!("HTTP version: {:?}", response.version());

    for name in ["server", "via", "content-type"] {
        println!(
            "{}: {:?}",
            name,
            response.headers().get(name)
        );
    }

    println!(
        "Elapsed time: {} ms",
        start_time.elapsed().as_millis()
    );

    let error_body = response
        .text()
        .await
        .unwrap_or_default()
        .replace(api_key.as_str(), "[REDACTED]");

    let excerpt: String = error_body.chars()
        .take(1000)
        .collect();

    println!("Response body: {}", excerpt);
    println!("===========================\n");

    return Err(format!(
        "Gemini API request failed: HTTP {}",
        status.as_u16()
    ));
}

    // 6. Parse the JSON response.
    let response_json: Value = response
        .json()
        .await
        .map_err(|_| "Invalid Gemini JSON response".to_string())?;

    let latency_ms = start_time.elapsed().as_millis() as u64;

    // 7. Extract the generated text.
    let candidate = &response_json["candidates"][0];

    let parts = candidate["content"]["parts"]
        .as_array()
        .ok_or("Gemini returned no content")?;

    let text = parts
        .iter()
        .filter(|part| {
            part["thought"].as_bool() != Some(true)
        })
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<&str>>()
        .join("");

    if text.trim().is_empty() {
        return Err("Gemini returned an empty response".to_string());
    }

    if candidate["finishReason"].as_str() != Some("STOP") {
        return Err("Gemini generation did not finish normally".to_string());
    }

    // 8. Extract resource usage.
    let usage = &response_json["usageMetadata"];

    Ok(GeminiResponse {
        text,
        model_id,
        input_tokens: usage["promptTokenCount"].as_u64(),
        output_tokens: usage["candidatesTokenCount"].as_u64(),
        thinking_tokens: usage["thoughtsTokenCount"].as_u64(),
        latency_ms,
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires Gemini API credentials and internet"]
    fn gemini_connection_test() {
        let result = tauri::async_runtime::block_on(
            generate_content(
                "Reply with exactly: IDEA API CONNECTED"
            )
        );

        match result {
            Ok(response) => {
                println!("\n===== GEMINI API TEST =====");
                println!("Model: {}", response.model_id);
                println!("Response: {}", response.text);
                println!("Input tokens: {:?}", response.input_tokens);
                println!("Output tokens: {:?}", response.output_tokens);
                println!("Thinking tokens: {:?}", response.thinking_tokens);
                println!("Latency: {} ms", response.latency_ms);
                println!("===========================\n");

                assert_eq!(
                    response.text.trim(),
                    "IDEA API CONNECTED"
                );
            }

            Err(error) => {
                panic!("Gemini API test failed: {}", error);
            }
        }
    }


    #[test]
    fn gemini_configuration_test() {

        // Verify valid configuration.
        let config = GeminiConfig::new(
            "test-api-key".to_string(),
            "models/test-model".to_string(),
        ).expect("Configuration validation failed");

        assert_eq!(config.model_id(), "test-model");

        // Reject empty API credentials.
        assert!(GeminiConfig::new(
            "".to_string(),
            "test-model".to_string(),
        ).is_err());

        // Reject empty model identification.
        assert!(GeminiConfig::new(
            "test-api-key".to_string(),
            "".to_string(),
        ).is_err());

        // Reject unsafe model identification.
        assert!(GeminiConfig::new(
            "test-api-key".to_string(),
            "../invalid-model".to_string(),
        ).is_err());

        println!("PASS: Valid configuration accepted");
        println!("PASS: Model identifier normalized");
        println!("PASS: Empty credentials rejected");
        println!("PASS: Invalid model identifiers rejected");
    }

}

