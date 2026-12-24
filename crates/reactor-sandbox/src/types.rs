use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Language {
    Cpp,
    Python,
    Rust,
}

impl Language {
    pub fn as_str(&self) -> &'static str {
        match self {
            Language::Cpp => "CPP",
            Language::Python => "PYTHON",
            Language::Rust => "RUST",
        }
    }

    pub fn source_filename(&self) -> &'static str {
        match self {
            Language::Cpp => "main.cpp",
            Language::Python => "main.py",
            Language::Rust => "main.rs",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionMode {
    OnlineJudge,
    RlVerifier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    Accepted,
    WrongAnswer,
    TimeLimitExceeded,
    MemoryLimitExceeded,
    RuntimeError,
    CompileError,
    SecurityViolation,
    InternalError,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Accepted => "ACCEPTED",
            Verdict::WrongAnswer => "WRONG_ANSWER",
            Verdict::TimeLimitExceeded => "TIME_LIMIT_EXCEEDED",
            Verdict::MemoryLimitExceeded => "MEMORY_LIMIT_EXCEEDED",
            Verdict::RuntimeError => "RUNTIME_ERROR",
            Verdict::CompileError => "COMPILE_ERROR",
            Verdict::SecurityViolation => "SECURITY_VIOLATION",
            Verdict::InternalError => "INTERNAL_ERROR",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLimits {
    pub time_limit_ms: u32,
    pub memory_limit_mb: u32,
    pub cpu_quota_pct: u32,
    pub max_pids: u32,
    pub max_output_bytes: u32,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            time_limit_ms: 2_000,
            memory_limit_mb: 128,
            cpu_quota_pct: 100,
            max_pids: 32,
            max_output_bytes: 65_536,
        }
    }
}

impl ResourceLimits {
    /// Normalize zeroed proto fields to safe production defaults and hard ceilings.
    pub fn normalized(&self) -> Self {
        let defaults = Self::default();
        Self {
            time_limit_ms: if self.time_limit_ms == 0 {
                defaults.time_limit_ms
            } else {
                self.time_limit_ms.clamp(50, 30_000)
            },
            memory_limit_mb: if self.memory_limit_mb == 0 {
                defaults.memory_limit_mb
            } else {
                self.memory_limit_mb.clamp(8, 2_048)
            },
            cpu_quota_pct: if self.cpu_quota_pct == 0 {
                defaults.cpu_quota_pct
            } else {
                self.cpu_quota_pct.clamp(5, 400)
            },
            max_pids: if self.max_pids == 0 {
                defaults.max_pids
            } else {
                self.max_pids.clamp(4, 256)
            },
            max_output_bytes: if self.max_output_bytes == 0 {
                defaults.max_output_bytes
            } else {
                self.max_output_bytes.clamp(1_024, 1_048_576)
            },
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TestCase {
    pub stdin: String,
    pub expected_stdout: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IsolationAudit {
    pub namespaces_active: bool,
    pub cgroup_v2_active: bool,
    pub seccomp_active: bool,
    pub ephemeral_fs_active: bool,
    pub detail: String,
}

impl IsolationAudit {
    pub fn all_active(&self) -> bool {
        self.namespaces_active
            && self.cgroup_v2_active
            && self.seccomp_active
            && self.ephemeral_fs_active
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestCaseResult {
    pub index: u32,
    pub verdict: Verdict,
    pub exec_time_ms: u32,
    pub peak_memory_kb: u64,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub signal: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteJob {
    pub job_id: String,
    pub language: Language,
    pub source_code: String,
    pub test_cases: Vec<TestCase>,
    pub limits: ResourceLimits,
    pub mode: ExecutionMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteOutcome {
    pub job_id: String,
    pub verdict: Verdict,
    pub reward_score: f64,
    pub compile_time_ms: u32,
    pub exec_time_ms: u32,
    pub teardown_time_ms: u32,
    pub peak_memory_kb: u64,
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub signal: i32,
    pub blocked_syscall: String,
    pub isolation_audit: IsolationAudit,
    pub case_results: Vec<TestCaseResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostCapabilities {
    pub host_os: String,
    pub cgroup_v2_available: bool,
    pub namespaces_available: bool,
    pub seccomp_available: bool,
    pub detail: String,
}

impl HostCapabilities {
    pub fn full_isolation_available(&self) -> bool {
        self.cgroup_v2_available && self.namespaces_available && self.seccomp_available
    }
}
