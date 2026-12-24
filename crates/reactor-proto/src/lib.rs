pub mod proto {
    tonic::include_proto!("reactor");
}

pub use proto::reactor_worker_client::ReactorWorkerClient;
pub use proto::reactor_worker_server::{ReactorWorker, ReactorWorkerServer};
pub use proto::*;
