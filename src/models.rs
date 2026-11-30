use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub postgres: &'static str,
    pub redis: &'static str,
}

#[derive(Debug, Deserialize)]
pub struct SubmitRequest {
    pub problem_id: i32,
    pub source_code: String,
}

#[derive(Debug, Serialize)]
pub struct SubmitResponse {
    pub submission_id: i32,
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SubmissionDetails {
    pub id: i32,
    pub problem_id: i32,
    pub status: String,
    pub time_ms: Option<i32>,
    pub memory_kb: Option<i32>,
    pub compiler_output: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ErrorResponse {
    pub error: String,
}
