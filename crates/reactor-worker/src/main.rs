mod pool;

use std::net::SocketAddr;

use clap::Parser;
use tonic::transport::Server;
use tracing_subscriber::{EnvFilter, fmt};

use reactor_proto::ReactorWorkerServer;

use crate::pool::ReactorWorkerService;

#[derive(Debug, Parser)]
#[command(name = "reactor-worker", about = "ReactorGrid gRPC Linux Kernel Sandbox Worker Pool")]
struct Args {
    /// Address to bind the tonic gRPC server.
    #[arg(long, env = "REACTOR_WORKER_ADDR", default_value = "0.0.0.0:50051")]
    addr: String,

    /// Maximum concurrent sandbox worker slots (defaults to logical CPU count).
    #[arg(long, env = "REACTOR_WORKERS")]
    workers: Option<usize>,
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
    let worker_count = args.workers.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    });

    let service = ReactorWorkerService::new(worker_count);
    tracing::info!(%addr, workers = worker_count, "starting reactor-worker gRPC server");

    Server::builder()
        .add_service(ReactorWorkerServer::new(service))
        .serve_with_shutdown(addr, shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("received shutdown signal, draining reactor-worker");
}
