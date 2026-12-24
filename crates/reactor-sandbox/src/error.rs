use thiserror::Error;

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("I/O error during {context}: {source}")]
    Io {
        context: &'static str,
        #[source]
        source: std::io::Error,
    },

    #[error("cgroup v2 error: {0}")]
    Cgroup(String),

    #[error("namespace isolation error: {0}")]
    Namespace(String),

    #[error("seccomp-bpf error: {0}")]
    Seccomp(String),

    #[error("ephemeral rootfs error: {0}")]
    Rootfs(String),

    #[error("invalid execution request: {0}")]
    InvalidRequest(String),

    #[error("platform isolation unavailable: {0}")]
    PlatformUnavailable(String),

    #[error("internal sandbox error: {0}")]
    Internal(String),
}

impl SandboxError {
    pub fn io(context: &'static str, source: std::io::Error) -> Self {
        Self::Io { context, source }
    }
}
