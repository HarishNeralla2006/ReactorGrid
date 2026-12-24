mod dto;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Json, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use clap::Parser;
use futures_util::StreamExt;
use tonic::transport::{Channel, Endpoint};
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use tracing_subscriber::{EnvFilter, fmt};

use reactor_proto::{PoolStatusRequest, ReactorWorkerClient};

use crate::dto::{
    HttpBatchVerifyRequest, HttpExecuteRequest, HttpPoolStatusResponse, batch_resp_to_http,
    disconnected_status, execute_resp_to_http, status_resp_to_http, to_proto_batch_req,
    to_proto_execute_req,
};

#[derive(Debug, Parser)]
#[command(name = "reactor-gateway", about = "ReactorGrid Axum HTTP + WebSocket API Gateway")]
struct Args {
    /// Address to bind the HTTP + WebSocket server.
    #[arg(long, env = "REACTOR_GATEWAY_ADDR", default_value = "0.0.0.0:8080")]
    addr: String,

    /// Upstream tonic gRPC URL for reactor-worker.
    #[arg(
        long,
        env = "REACTOR_WORKER_URL",
        default_value = "http://127.0.0.1:50051"
    )]
    worker_url: String,

    /// Optional static web dashboard directory (web/dist).
    #[arg(long, env = "REACTOR_STATIC_DIR", default_value = "web/dist")]
    static_dir: PathBuf,
}

#[derive(Clone)]
struct AppState {
    worker_client: ReactorWorkerClient<Channel>,
    worker_url: Arc<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let addr: SocketAddr = args.addr.parse()?;

    let endpoint = Endpoint::from_shared(args.worker_url.clone())?
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(90))
        .tcp_keepalive(Some(Duration::from_secs(30)));
    // Lazy connect allows gateway to start independently of reactor-worker startup ordering.
    let channel = endpoint.connect_lazy();
    let worker_client = ReactorWorkerClient::new(channel);

    let state = AppState {
        worker_client,
        worker_url: Arc::new(args.worker_url.clone()),
    };

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let mut app = Router::new()
        .route("/health", get(health_handler))
        .route("/metrics", get(metrics_handler))
        .route("/v1/execute", post(execute_handler))
        .route("/v1/batch-verify", post(batch_verify_handler))
        .route("/v1/status", get(status_handler))
        .route("/v1/telemetry", get(ws_telemetry_handler))
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let index_file = args.static_dir.join("index.html");
    if index_file.exists() {
        tracing::info!(dir = %args.static_dir.display(), "serving static web dashboard");
        let serve_dir = ServeDir::new(&args.static_dir).fallback(ServeFile::new(index_file));
        app = app.fallback_service(serve_dir);
    } else {
        tracing::info!(
            dir = %args.static_dir.display(),
            "static web/dist directory not found; serving API endpoints only"
        );
    }

    tracing::info!(
        %addr,
        worker_url = %args.worker_url,
        "starting reactor-gateway HTTP/WebSocket server"
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn health_handler(State(state): State<AppState>) -> impl IntoResponse {
    let mut client = state.worker_client.clone();
    let worker_ok = client.get_pool_status(PoolStatusRequest {}).await.is_ok();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "status": "ok",
            "worker_connected": worker_ok,
            "worker_url": state.worker_url.as_str(),
        })),
    )
}

async fn execute_handler(
    State(state): State<AppState>,
    Json(payload): Json<HttpExecuteRequest>,
) -> Response {
    let proto_req = match to_proto_execute_req(payload) {
        Ok(req) => req,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response();
        }
    };

    let mut client = state.worker_client.clone();
    match client.execute(proto_req).await {
        Ok(resp) => (StatusCode::OK, Json(execute_resp_to_http(resp.into_inner()))).into_response(),
        Err(status) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": format!("reactor-worker gRPC error: {}", status.message()),
                "code": status.code().to_string(),
            })),
        )
            .into_response(),
    }
}

async fn batch_verify_handler(
    State(state): State<AppState>,
    Json(payload): Json<HttpBatchVerifyRequest>,
) -> Response {
    let proto_req = match to_proto_batch_req(payload) {
        Ok(req) => req,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": msg })),
            )
                .into_response();
        }
    };

    let mut client = state.worker_client.clone();
    match client.batch_verify(proto_req).await {
        Ok(resp) => (StatusCode::OK, Json(batch_resp_to_http(resp.into_inner()))).into_response(),
        Err(status) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({
                "error": format!("reactor-worker batch_verify gRPC error: {}", status.message()),
                "code": status.code().to_string(),
            })),
        )
            .into_response(),
    }
}

async fn fetch_pool_status(state: &AppState) -> HttpPoolStatusResponse {
    let mut client = state.worker_client.clone();
    match client.get_pool_status(PoolStatusRequest {}).await {
        Ok(resp) => status_resp_to_http(resp.into_inner()),
        Err(err) => disconnected_status(format!(
            "reactor-worker unreachable at {}: {}",
            state.worker_url,
            err.message()
        )),
    }
}

async fn status_handler(State(state): State<AppState>) -> impl IntoResponse {
    let status = fetch_pool_status(&state).await;
    let code = if status.worker_connected {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(status))
}

async fn metrics_handler(State(state): State<AppState>) -> impl IntoResponse {
    let s = fetch_pool_status(&state).await;
    let body = format!(
        "# HELP reactor_worker_connected Whether the gRPC reactor-worker upstream is reachable.\n\
# TYPE reactor_worker_connected gauge\n\
reactor_worker_connected {}\n\
# HELP reactor_workers_total Configured sandbox worker pool size.\n\
# TYPE reactor_workers_total gauge\n\
reactor_workers_total {}\n\
# HELP reactor_workers_busy Currently busy sandbox worker slots.\n\
# TYPE reactor_workers_busy gauge\n\
reactor_workers_busy {}\n\
# HELP reactor_jobs_total Total jobs processed by the worker pool.\n\
# TYPE reactor_jobs_total counter\n\
reactor_jobs_total {}\n\
# HELP reactor_verdicts_total Job verdicts breakdown.\n\
# TYPE reactor_verdicts_total counter\n\
reactor_verdicts_total{{verdict=\"ACCEPTED\"}} {}\n\
reactor_verdicts_total{{verdict=\"SECURITY_VIOLATION\"}} {}\n\
reactor_verdicts_total{{verdict=\"MEMORY_LIMIT_EXCEEDED\"}} {}\n\
reactor_verdicts_total{{verdict=\"TIME_LIMIT_EXCEEDED\"}} {}\n\
reactor_verdicts_total{{verdict=\"OTHER_REJECTED\"}} {}\n\
# HELP reactor_throughput_eps Rolling executions per second.\n\
# TYPE reactor_throughput_eps gauge\n\
reactor_throughput_eps {:.3}\n\
# HELP reactor_teardown_duration_ms Teardown latency quantiles in milliseconds.\n\
# TYPE reactor_teardown_duration_ms gauge\n\
reactor_teardown_duration_ms{{quantile=\"0.5\"}} {:.2}\n\
reactor_teardown_duration_ms{{quantile=\"0.95\"}} {:.2}\n\
reactor_teardown_duration_ms{{quantile=\"0.99\"}} {:.2}\n\
# HELP reactor_isolation_available Host kernel isolation capability flags.\n\
# TYPE reactor_isolation_available gauge\n\
reactor_isolation_available{{layer=\"namespaces\"}} {}\n\
reactor_isolation_available{{layer=\"cgroup_v2\"}} {}\n\
reactor_isolation_available{{layer=\"seccomp\"}} {}\n",
        u8::from(s.worker_connected),
        s.total_workers,
        s.busy_workers,
        s.jobs_total,
        s.accepted_total,
        s.security_violations_total,
        s.mle_total,
        s.tle_total,
        s.rejected_total
            .saturating_sub(s.security_violations_total + s.mle_total + s.tle_total),
        s.throughput_eps,
        s.teardown_p50_ms,
        s.teardown_p95_ms,
        s.teardown_p99_ms,
        u8::from(s.namespaces_available),
        u8::from(s.cgroup_v2_available),
        u8::from(s.seccomp_available),
    );

    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
        )],
        body,
    )
}

async fn ws_telemetry_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| telemetry_stream(socket, state))
}

async fn telemetry_stream(mut socket: WebSocket, state: AppState) {
    // 4 Hz live telemetry push (every 250 ms).
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let snapshot = fetch_pool_status(&state).await;
                let Ok(json) = serde_json::to_string(&snapshot) else {
                    continue;
                };
                if socket.send(Message::Text(json.into())).await.is_err() {
                    break;
                }
            }
            incoming = socket.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(Message::Ping(p))) => {
                        if socket.send(Message::Pong(p)).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("received shutdown signal, stopping reactor-gateway");
}
