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

pub async fn generate_content(
    prompt: &str,
) -> Result<GeminiResponse, String> {

    // 1. Load environment configuration.
    dotenvy::dotenv().ok();

    #[cfg(debug_assertions)]
    {
        let env_path = std::path::Path::new(
            env!("CARGO_MANIFEST_DIR")
        ).join(".env");

        dotenvy::from_path(env_path).ok();
    }

    let api_key = env::var("GEMINI_API_KEY")
        .map_err(|_| "GEMINI_API_KEY is missing".to_string())?;

    let configured_model = env::var("GEMINI_MODEL")
        .map_err(|_| "GEMINI_MODEL is missing".to_string())?;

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

    if prompt.trim().is_empty() {
        return Err("Prompt cannot be empty".to_string());
    }

    // 2. Construct the Gemini API endpoint.
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model_id
    );

    // 3. Prepare the request body.
    let request_body = json!({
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

    // 4. Create the HTTP client.
    let client = Client::builder()
        .timeout(Duration::from_secs(120))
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
}

