use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::agent_workspace::{
    AgentStatusReport, DeployRequest, ImproveRequest, RecursiveAgentWorkspace, WorkspaceError,
    WorkspaceErrorKind,
};

const INDEX_HTML: &str = include_str!("../../_representations/index.html");
const APP_JS: &str = include_str!("../../_representations/app.js");
const STYLES_CSS: &str = include_str!("../../_representations/styles.css");
const MAX_HTTP_BODY_BYTES: usize = 64 * 1024;
const DEFAULT_MINIMUM_LATENCY_MS: u32 = 600_000;

#[derive(Clone)]
struct AppState {
    workspace: Arc<RecursiveAgentWorkspace>,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl From<WorkspaceError> for ApiError {
    fn from(error: WorkspaceError) -> Self {
        let status = match error.kind {
            WorkspaceErrorKind::InvalidRequest => StatusCode::BAD_REQUEST,
            WorkspaceErrorKind::NotFound => StatusCode::NOT_FOUND,
            WorkspaceErrorKind::Conflict => StatusCode::CONFLICT,
            WorkspaceErrorKind::LimitExceeded => StatusCode::PAYLOAD_TOO_LARGE,
            WorkspaceErrorKind::ReadFailed => StatusCode::INTERNAL_SERVER_ERROR,
            WorkspaceErrorKind::WriteFailed => StatusCode::INTERNAL_SERVER_ERROR,
            WorkspaceErrorKind::ValidationFailed => StatusCode::UNPROCESSABLE_ENTITY,
            WorkspaceErrorKind::ExecutionFailed => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: error.message,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({"ok": false, "error": self.message})),
        )
            .into_response()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TestBody {
    #[serde(default = "default_minimum_latency_ms")]
    minimum_latency_ms: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImproveBody {
    #[serde(default = "default_minimum_latency_ms")]
    minimum_latency_ms: u32,
    #[serde(default = "default_iterations")]
    iterations: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeployBody {
    confirm: bool,
    reviewed_by: String,
    rationale: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompareBody {
    agent1: String,
    agent2: String,
}

pub async fn serve(
    workspace: Arc<RecursiveAgentWorkspace>,
    bind: SocketAddr,
) -> Result<(), std::io::Error> {
    if !bind.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "The IWS Recursive Improvement UI binds to loopback only",
        ));
    }

    let app = Router::new()
        .route("/", get(index))
        .route("/app.js", get(app_js))
        .route("/styles.css", get(styles_css))
        .route("/api/health", get(health))
        .route("/api/actions", get(actions))
        .route("/api/status", get(status))
        .route("/api/agents/compare", post(compare))
        .route("/api/plan", post(plan))
        .route("/api/generate-next", post(generate_next))
        .route("/api/agents/{agent_id}/construct", post(construct))
        .route("/api/agents/{agent_id}/evaluate", post(evaluate))
        .route("/api/agents/{agent_id}/test", post(test))
        .route("/api/agents/{agent_id}/improve", post(improve))
        .route("/api/agents/{agent_id}/deploy", post(deploy))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
        .with_state(AppState { workspace });

    let listener = TcpListener::bind(bind).await?;
    eprintln!("IWS Recursive Improvement: http://{bind}/");
    axum::serve(listener, app)
        .await
        .map_err(|error| std::io::Error::other(format!("server stopped: {error}")))
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn app_js() -> Response {
    asset("text/javascript; charset=utf-8", APP_JS)
}

async fn styles_css() -> Response {
    asset("text/css; charset=utf-8", STYLES_CSS)
}

fn asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
        Body::from(body),
    )
        .into_response()
}

async fn health() -> Json<Value> {
    Json(json!({"ok": true, "service": "iws-recursive-improvement"}))
}

async fn actions() -> Json<Value> {
    Json(json!({
        "actions": [
            "agent_plan", "agent_generate", "agent_create", "agent_evaluate",
            "agent_test", "agent_improve", "agent_deploy", "agent_status"
        ],
        "agentic_integration": "deferred",
        "llm_enabled": false
    }))
}

async fn status(State(state): State<AppState>) -> Result<Json<AgentStatusReport>, ApiError> {
    Ok(Json(state.workspace.status()?))
}

async fn compare(
    State(state): State<AppState>,
    Json(body): Json<CompareBody>,
) -> Result<Json<Value>, ApiError> {
    let comparison = state.workspace.compare(&body.agent1, &body.agent2)?;
    serde_json::to_value(comparison)
        .map(Json)
        .map_err(|error| ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        })
}

async fn plan(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let plan = state.workspace.plan_next()?;
    let value = serde_json::to_value(plan).map_err(|error| ApiError {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: error.to_string(),
    })?;
    Ok(Json(value))
}

async fn generate_next(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let report = state.workspace.generate_next()?;
    let value = serde_json::to_value(report).map_err(|error| ApiError {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        message: error.to_string(),
    })?;
    Ok(Json(value))
}

async fn construct(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let construction = state.workspace.construct(&agent_id)?;
    let evaluation = state.workspace.evaluate(&agent_id)?;
    Ok(Json(json!({
        "construction": construction,
        "evaluation": evaluation
    })))
}

async fn evaluate(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        serde_json::to_value(state.workspace.evaluate(&agent_id)?).map_err(|error| ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        })?,
    ))
}

async fn test(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
    Json(body): Json<TestBody>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        serde_json::to_value(state.workspace.test(&agent_id, body.minimum_latency_ms)?).map_err(
            |error| ApiError {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                message: error.to_string(),
            },
        )?,
    ))
}

async fn improve(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
    Json(body): Json<ImproveBody>,
) -> Result<Json<Value>, ApiError> {
    let report = state.workspace.improve(ImproveRequest {
        agent_id,
        minimum_latency_ms: body.minimum_latency_ms,
        iterations: body.iterations,
    })?;
    Ok(Json(serde_json::to_value(report).map_err(|error| {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    })?))
}

async fn deploy(
    State(state): State<AppState>,
    Path(agent_id): Path<String>,
    Json(body): Json<DeployBody>,
) -> Result<Json<Value>, ApiError> {
    let record = state.workspace.deploy(DeployRequest {
        agent_id,
        confirm: body.confirm,
        reviewed_by: body.reviewed_by,
        rationale: body.rationale,
    })?;
    Ok(Json(serde_json::to_value(record).map_err(|error| {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: error.to_string(),
        }
    })?))
}

fn default_minimum_latency_ms() -> u32 {
    DEFAULT_MINIMUM_LATENCY_MS
}

fn default_iterations() -> u32 {
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ui_is_iws_branded_and_uses_same_origin_api() {
        assert!(INDEX_HTML.contains("Information Welfare System"));
        assert!(INDEX_HTML.contains("Generate next agent"));
        assert!(INDEX_HTML.contains("Constructed IPP nodes"));
        assert!(INDEX_HTML.contains("Candidate comparison"));
        assert!(INDEX_HTML.contains("Run all checks"));
        assert!(APP_JS.contains("/api/generate-next"));
        assert!(APP_JS.contains("/api/agents/compare"));
        assert!(APP_JS.contains("/api/agents/"));
        assert!(!INDEX_HTML.contains("https://"));
    }

    #[test]
    fn only_loopback_addresses_are_allowed() {
        assert!(
            "127.0.0.1:8765"
                .parse::<SocketAddr>()
                .unwrap()
                .ip()
                .is_loopback()
        );
        assert!(
            !"0.0.0.0:8765"
                .parse::<SocketAddr>()
                .unwrap()
                .ip()
                .is_loopback()
        );
    }
}
