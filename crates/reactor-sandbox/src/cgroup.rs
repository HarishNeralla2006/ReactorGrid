use std::path::PathBuf;

/// Default root directory for ephemeral per-job cgroups v2 leaf nodes.
pub const DEFAULT_CGROUP_ROOT: &str = "/sys/fs/cgroup/reactorgrid";

pub fn configured_cgroup_root() -> PathBuf {
    std::env::var_os("REACTOR_CGROUP_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_CGROUP_ROOT))
}

#[derive(Debug, Clone)]
pub struct CgroupProbe {
    pub available: bool,
    pub root: PathBuf,
    pub controllers: Vec<String>,
    pub detail: String,
}

#[cfg(target_os = "linux")]
pub mod platform {
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use nix::sys::signal::{self, Signal};
    use nix::sys::statfs::{FsType, statfs};
    use nix::unistd::Pid;
    use tracing::{debug, warn};

    use super::{CgroupProbe, configured_cgroup_root};
    use crate::error::SandboxError;
    use crate::types::ResourceLimits;

    const CGROUP2_SUPER_MAGIC: FsType = FsType(0x6367_7270);
    const REQUIRED_CONTROLLERS: [&str; 3] = ["cpu", "memory", "pids"];

    pub fn probe_cgroup_v2() -> CgroupProbe {
        let root = configured_cgroup_root();
        let mount_root = Path::new("/sys/fs/cgroup");

        let is_cg2 = statfs(mount_root)
            .map(|s| s.filesystem_type() == CGROUP2_SUPER_MAGIC)
            .unwrap_or(false)
            || mount_root.join("cgroup.controllers").exists();

        if !is_cg2 {
            return CgroupProbe {
                available: false,
                root,
                controllers: Vec::new(),
                detail: "cgroups v2 (cgroup2fs) is not mounted at /sys/fs/cgroup".to_string(),
            };
        }

        // Ensure parent delegated directory exists if we have permission.
        if !root.exists() {
            if let Err(err) = fs::create_dir_all(&root) {
                return CgroupProbe {
                    available: false,
                    root: root.clone(),
                    controllers: Vec::new(),
                    detail: format!(
                        "Cannot create delegated cgroup root {}: {} (run scripts/delegate_cgroup.sh)",
                        root.display(),
                        err
                    ),
                };
            }
        }

        // Best-effort enable controllers in parent and delegated subtree_control.
        ensure_subtree_controllers(mount_root);
        ensure_subtree_controllers(&root);

        let controllers_path = root.join("cgroup.controllers");
        let subtree_path = root.join("cgroup.subtree_control");
        let controllers_raw = fs::read_to_string(&controllers_path).unwrap_or_default();
        let subtree_raw = fs::read_to_string(&subtree_path).unwrap_or_default();

        let controllers: Vec<String> = controllers_raw
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();
        let subtree: Vec<String> = subtree_raw
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();

        let missing: Vec<&str> = REQUIRED_CONTROLLERS
            .iter()
            .copied()
            .filter(|c| !subtree.iter().any(|s| s == c))
            .collect();

        // Check actual write access by creating and removing a unique canary directory
        // (avoids races when multiple tests probe concurrently within one process).
        static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
        let canary = root.join(format!(".probe_{}_{}", std::process::id(), seq));
        let writable = match fs::create_dir(&canary) {
            Ok(()) => {
                let _ = fs::remove_dir(&canary);
                true
            }
            Err(_) => false,
        };

        if !writable {
            return CgroupProbe {
                available: false,
                root: root.clone(),
                controllers,
                detail: format!(
                    "Delegated cgroup root {} is not writable (run scripts/delegate_cgroup.sh)",
                    root.display()
                ),
            };
        }

        if !missing.is_empty() {
            return CgroupProbe {
                available: true,
                root: root.clone(),
                controllers,
                detail: format!(
                    "cgroups v2 active at {} but subtree controllers missing: [{}]",
                    root.display(),
                    missing.join(", ")
                ),
            };
        }

        CgroupProbe {
            available: true,
            root,
            controllers,
            detail: "cgroups v2 unified hierarchy active with cpu, memory, pids".to_string(),
        }
    }

    fn ensure_subtree_controllers(dir: &Path) {
        let avail = fs::read_to_string(dir.join("cgroup.controllers")).unwrap_or_default();
        let subtree_file = dir.join("cgroup.subtree_control");
        let existing = fs::read_to_string(&subtree_file).unwrap_or_default();

        for ctrl in REQUIRED_CONTROLLERS {
            let has_avail = avail.split_whitespace().any(|c| c == ctrl);
            let has_enabled = existing.split_whitespace().any(|c| c == ctrl);
            if has_avail && !has_enabled {
                if let Err(err) = write_file_raw(&subtree_file, &format!("+{ctrl}\n")) {
                    debug!(
                        dir = %dir.display(),
                        controller = ctrl,
                        error = %err,
                        "could not enable cgroup controller in subtree_control"
                    );
                }
            }
        }
    }

    fn write_file_raw(path: &Path, value: &str) -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).open(path)?;
        file.write_all(value.as_bytes())?;
        Ok(())
    }

    pub struct JobCgroup {
        path: PathBuf,
        cleaned: bool,
        attached: AtomicBool,
        pub memory_enforced: bool,
        pub cpu_enforced: bool,
        pub pids_enforced: bool,
        pub swap_disabled: bool,
        pub detail: String,
    }

    impl JobCgroup {
        pub fn create(tag: &str, limits: &ResourceLimits) -> Result<Self, SandboxError> {
            let root = configured_cgroup_root();
            if !root.exists() {
                fs::create_dir_all(&root).map_err(|e| {
                    SandboxError::Cgroup(format!(
                        "create cgroup root {}: {}",
                        root.display(),
                        e
                    ))
                })?;
            }
            ensure_subtree_controllers(Path::new("/sys/fs/cgroup"));
            ensure_subtree_controllers(&root);

            let safe_tag: String = tag
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let path = root.join(format!("job_{safe_tag}"));
            if path.exists() {
                let _ = fs::remove_dir(&path);
            }
            fs::create_dir(&path).map_err(|e| {
                SandboxError::Cgroup(format!("create leaf cgroup {}: {}", path.display(), e))
            })?;

            let mut warnings = Vec::new();

            // Hard memory cap in bytes.
            let mem_bytes = u64::from(limits.memory_limit_mb) * 1024 * 1024;
            let memory_enforced = match write_file_raw(&path.join("memory.max"), &mem_bytes.to_string()) {
                Ok(()) => true,
                Err(e) => {
                    warnings.push(format!("memory.max failed: {e}"));
                    false
                }
            };

            // Disable swap escape (best-effort if swap controller absent on kernel).
            let swap_disabled = match write_file_raw(&path.join("memory.swap.max"), "0") {
                Ok(()) => true,
                Err(e) => {
                    debug!(error = %e, "memory.swap.max unavailable on this kernel");
                    false
                }
            };

            // CPU bandwidth quota: cpu_quota_pct% of 1 core over a 100ms period.
            let quota_us = u64::from(limits.cpu_quota_pct.clamp(5, 400)) * 1_000;
            let cpu_enforced =
                match write_file_raw(&path.join("cpu.max"), &format!("{quota_us} 100000")) {
                    Ok(()) => true,
                    Err(e) => {
                        warnings.push(format!("cpu.max failed: {e}"));
                        false
                    }
                };

            // PID limit immediately neutralizes fork bombs.
            let pids_enforced =
                match write_file_raw(&path.join("pids.max"), &limits.max_pids.to_string()) {
                    Ok(()) => true,
                    Err(e) => {
                        warnings.push(format!("pids.max failed: {e}"));
                        false
                    }
                };

            let detail = if warnings.is_empty() {
                format!(
                    "memory.max={}MB, swap=0, cpu.max={}%, pids.max={}",
                    limits.memory_limit_mb, limits.cpu_quota_pct, limits.max_pids
                )
            } else {
                warnings.join("; ")
            };

            Ok(Self {
                path,
                cleaned: false,
                attached: AtomicBool::new(false),
                memory_enforced,
                cpu_enforced,
                pids_enforced,
                swap_disabled,
                detail,
            })
        }

        pub fn path(&self) -> &Path {
            &self.path
        }

        pub fn is_fully_enforced(&self) -> bool {
            self.memory_enforced && self.cpu_enforced && self.pids_enforced
        }

        pub fn is_attached(&self) -> bool {
            self.attached.load(Ordering::Acquire)
        }

        pub fn add_pid(&self, pid: u32) -> Result<(), SandboxError> {
            let res = write_file_raw(&self.path.join("cgroup.procs"), &pid.to_string()).map_err(|e| {
                SandboxError::Cgroup(format!(
                    "attach pid {pid} to {}: {}",
                    self.path.display(),
                    e
                ))
            });
            if res.is_ok() {
                self.attached.store(true, Ordering::Release);
            }
            res
        }

        pub fn read_memory_peak_kb(&self) -> u64 {
            let bytes = fs::read_to_string(self.path.join("memory.peak"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .or_else(|| {
                    fs::read_to_string(self.path.join("memory.current"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                })
                .unwrap_or(0);
            bytes / 1024
        }

        pub fn read_oom_kill_count(&self) -> u64 {
            parse_event_counter(&self.path.join("memory.events"), "oom_kill")
        }

        pub fn read_pids_max_hits(&self) -> u64 {
            parse_event_counter(&self.path.join("pids.events"), "max")
        }

        pub fn kill_all(&self) {
            let kill_file = self.path.join("cgroup.kill");
            if kill_file.exists() {
                if let Err(err) = write_file_raw(&kill_file, "1") {
                    debug!(path = %self.path.display(), error = %err, "cgroup.kill failed, falling back to SIGKILL");
                    self.sigkill_procs();
                }
            } else {
                self.sigkill_procs();
            }
        }

        fn sigkill_procs(&self) {
            if let Ok(content) = fs::read_to_string(self.path.join("cgroup.procs")) {
                for line in content.lines() {
                    if let Ok(pid) = line.trim().parse::<i32>() {
                        let _ = signal::kill(Pid::from_raw(pid), Signal::SIGKILL);
                    }
                }
            }
        }

        pub fn kill_and_remove(&mut self) -> Result<(), SandboxError> {
            if self.cleaned {
                return Ok(());
            }
            self.cleaned = true;

            let deadline = Instant::now() + Duration::from_millis(250);
            loop {
                self.kill_all();
                let procs = fs::read_to_string(self.path.join("cgroup.procs")).unwrap_or_default();
                if procs.trim().is_empty() || Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }

            if self.path.exists() {
                // Retry briefly while kernel finishes reaping zombie tasks.
                let mut last_err = None;
                for _ in 0..20 {
                    match fs::remove_dir(&self.path) {
                        Ok(()) => {
                            last_err = None;
                            break;
                        }
                        Err(e) => {
                            last_err = Some(e);
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                }
                if let Some(e) = last_err {
                    warn!(path = %self.path.display(), error = %e, "failed to remove leaf cgroup");
                    return Err(SandboxError::Cgroup(format!(
                        "remove leaf cgroup {}: {}",
                        self.path.display(),
                        e
                    )));
                }
            }
            Ok(())
        }
    }

    impl Drop for JobCgroup {
        fn drop(&mut self) {
            if !self.cleaned {
                let _ = self.kill_and_remove();
            }
        }
    }

    fn parse_event_counter(path: &Path, key: &str) -> u64 {
        let Ok(contents) = fs::read_to_string(path) else {
            return 0;
        };
        for line in contents.lines() {
            let mut parts = line.split_whitespace();
            if parts.next() == Some(key) {
                if let Some(val) = parts.next() {
                    if let Ok(n) = val.parse::<u64>() {
                        return n;
                    }
                }
            }
        }
        0
    }
}

#[cfg(not(target_os = "linux"))]
pub mod platform {
    use super::{CgroupProbe, configured_cgroup_root};
    use crate::error::SandboxError;
    use crate::types::ResourceLimits;

    pub fn probe_cgroup_v2() -> CgroupProbe {
        CgroupProbe {
            available: false,
            root: configured_cgroup_root(),
            controllers: Vec::new(),
            detail: format!(
                "Host OS '{}' does not provide Linux cgroups v2",
                std::env::consts::OS
            ),
        }
    }

    pub struct JobCgroup;

    impl JobCgroup {
        pub fn create(_tag: &str, _limits: &ResourceLimits) -> Result<Self, SandboxError> {
            Err(SandboxError::PlatformUnavailable(
                "cgroups v2 requires Linux".to_string(),
            ))
        }
        pub fn is_fully_enforced(&self) -> bool {
            false
        }
        pub fn is_attached(&self) -> bool {
            false
        }
        pub fn add_pid(&self, _pid: u32) -> Result<(), SandboxError> {
            Ok(())
        }
        pub fn read_memory_peak_kb(&self) -> u64 {
            0
        }
        pub fn read_oom_kill_count(&self) -> u64 {
            0
        }
        pub fn read_pids_max_hits(&self) -> u64 {
            0
        }
        pub fn kill_all(&self) {}
        pub fn kill_and_remove(&mut self) -> Result<(), SandboxError> {
            Ok(())
        }
    }
}

pub use platform::{JobCgroup, probe_cgroup_v2};
