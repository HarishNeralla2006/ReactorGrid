//! Linux namespace isolation engine (`CLONE_NEWPID`, `CLONE_NEWNET`, `CLONE_NEWNS`,
//! `CLONE_NEWIPC`, `CLONE_NEWUTS`, plus rootless `CLONE_NEWUSER` UID/GID mapping).
//!
//! Uses a classic container double-fork architecture so the untrusted target executes
//! as PID 1 inside its own PID namespace, synchronized with the parent via a pipe so
//! the parent attaches the child PID to its leaf cgroups v2 node *before* `execve`.

#[cfg(target_os = "linux")]
pub mod platform {
    use std::ffi::CString;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use nix::sched::{CloneFlags, unshare};
    use nix::unistd::{geteuid, getgid, getuid};
    use seccompiler::BpfProgram;

    use crate::cgroup::JobCgroup;
    use crate::error::SandboxError;
    use crate::rootfs::platform::{RootfsMountPlan, enter_isolated_rootfs_raw};
    use crate::seccomp::platform::apply_compiled_filter_raw;
    use crate::types::ResourceLimits;

    // Status bitmask written by grandchild over the CLOEXEC telemetry pipe right before execve.
    const FLAG_NAMESPACES: u8 = 1 << 0;
    const FLAG_EPHEMERAL_FS: u8 = 1 << 1;
    const FLAG_SECCOMP: u8 = 1 << 2;
    const FLAG_USERNS: u8 = 1 << 3;
    const FLAG_EXEC_FAILED: u8 = 1 << 7;

    #[derive(Debug, Clone)]
    pub struct SpawnTelemetry {
        pub namespaces_active: bool,
        pub ephemeral_fs_active: bool,
        pub seccomp_active: bool,
        pub userns_used: bool,
        pub exec_failed: bool,
        pub detail_code: u8,
    }

    pub struct IsolatedChild {
        /// Intermediate namespace init shim PID (waits on inner PID 1 and propagates status).
        pub shim_pid: i32,
        pub stdin_fd: i32,
        pub stdout_fd: i32,
        pub stderr_fd: i32,
        pub telemetry: SpawnTelemetry,
    }

    pub fn probe_namespaces_available() -> (bool, String) {
        let userns_disabled = fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok())
            == Some(0);
        let is_root = geteuid().is_root();
        let has_ns_proc = Path::new("/proc/self/ns/pid").exists()
            && Path::new("/proc/self/ns/net").exists()
            && Path::new("/proc/self/ns/mnt").exists()
            && Path::new("/proc/self/ns/ipc").exists()
            && Path::new("/proc/self/ns/uts").exists();

        if !has_ns_proc {
            return (
                false,
                "Kernel /proc/self/ns/{pid,net,mnt,ipc,uts} interfaces missing".to_string(),
            );
        }
        if !is_root && userns_disabled {
            return (
                false,
                "Unprivileged user namespaces disabled (sysctl kernel.unprivileged_userns_clone=0)"
                    .to_string(),
            );
        }
        if is_root {
            (
                true,
                "PID/NET/MNT/IPC/UTS namespaces available (privileged mode)".to_string(),
            )
        } else {
            (
                true,
                "PID/NET/MNT/IPC/UTS + rootless USER namespace available".to_string(),
            )
        }
    }

    /// Spawn `program` with `args` inside a fresh double-forked PID/NET/MNT/IPC/UTS
    /// namespace, attached to `cgroup`, jailed inside `mount_plan`, and locked down
    /// with `bpf_prog` right before `execve`.
    pub fn spawn_isolated(
        program: &str,
        args: &[String],
        mount_plan: &RootfsMountPlan,
        cgroup: Option<&JobCgroup>,
        bpf_prog: Option<&BpfProgram>,
        limits: &ResourceLimits,
        env_vars: &[String],
    ) -> Result<IsolatedChild, SandboxError> {
        let prog_c = CString::new(program)
            .map_err(|e| SandboxError::Namespace(format!("invalid program path: {e}")))?;
        let mut argv_c = Vec::with_capacity(args.len());
        for a in args {
            argv_c.push(
                CString::new(a.as_str())
                    .map_err(|e| SandboxError::Namespace(format!("invalid arg: {e}")))?,
            );
        }
        let mut argv_ptrs: Vec<*const libc::c_char> = argv_c.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(std::ptr::null());

        let mut env_c = Vec::with_capacity(env_vars.len());
        for e in env_vars {
            env_c.push(
                CString::new(e.as_str())
                    .map_err(|err| SandboxError::Namespace(format!("invalid env: {err}")))?,
            );
        }
        let mut env_ptrs: Vec<*const libc::c_char> = env_c.iter().map(|s| s.as_ptr()).collect();
        env_ptrs.push(std::ptr::null());

        // Pre-format rootless UID/GID maps before fork so child does zero allocations.
        let is_root = geteuid().is_root();
        let uid_map = CString::new(format!("0 {} 1\n", getuid().as_raw())).unwrap();
        let gid_map = CString::new(format!("0 {} 1\n", getgid().as_raw())).unwrap();
        let cpu_limit_secs = ((u64::from(limits.time_limit_ms) + 999) / 1_000).saturating_add(2);
        let fsize_limit = u64::from(limits.max_output_bytes.max(16 * 1024 * 1024 / 4)) * 4;

        let make_pipe = || -> Result<[i32; 2], SandboxError> {
            let mut fds = [0i32; 2];
            if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                return Err(SandboxError::io("pipe2", std::io::Error::last_os_error()));
            }
            Ok(fds)
        };

        let stdin_pipe = make_pipe()?;
        let stdout_pipe = make_pipe()?;
        let stderr_pipe = make_pipe()?;
        let sync_pipe = make_pipe()?; // Parent -> Child: "cgroup ready, proceed"
        let status_pipe = make_pipe()?; // Grandchild -> Parent: SpawnTelemetry bitmask

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            for p in [stdin_pipe, stdout_pipe, stderr_pipe, sync_pipe, status_pipe] {
                unsafe {
                    libc::close(p[0]);
                    libc::close(p[1]);
                }
            }
            return Err(SandboxError::io("fork shim", std::io::Error::last_os_error()));
        }

        if pid == 0 {
            // === CHILD 1 (async-signal-safe namespace shim) ===
            unsafe {
                libc::close(stdin_pipe[1]);
                libc::close(stdout_pipe[0]);
                libc::close(stderr_pipe[0]);
                libc::close(sync_pipe[1]);
                libc::close(status_pipe[0]);

                // Wait until parent attaches our PID to the leaf cgroup v2 node
                // so the entire namespace tree inherits hard quotas from birth.
                let mut go: u8 = 0;
                let _ = libc::read(sync_pipe[0], &mut go as *mut u8 as *mut libc::c_void, 1);
                libc::close(sync_pipe[0]);

                let mut flags: u8 = 0;

                // Rootless user namespace first when not running as root.
                if !is_root {
                    if unshare(CloneFlags::CLONE_NEWUSER).is_ok() {
                        flags |= FLAG_USERNS;
                        write_proc_file(c"/proc/self/setgroups".as_ptr(), b"deny\n");
                        write_proc_file(c"/proc/self/uid_map".as_ptr(), uid_map.as_bytes());
                        write_proc_file(c"/proc/self/gid_map".as_ptr(), gid_map.as_bytes());
                    }
                }

                // Isolate PID, NET (no external network), MNT, IPC, UTS namespaces.
                let ns_flags = CloneFlags::CLONE_NEWPID
                    | CloneFlags::CLONE_NEWNET
                    | CloneFlags::CLONE_NEWNS
                    | CloneFlags::CLONE_NEWIPC
                    | CloneFlags::CLONE_NEWUTS;
                let ns_ok = unshare(ns_flags).is_ok();
                if ns_ok {
                    flags |= FLAG_NAMESPACES;
                }

                // Double-fork so grandchild enters the new PID namespace as PID 1.
                let inner_pid = libc::fork();
                if inner_pid < 0 {
                    let msg = [flags | FLAG_EXEC_FAILED, 1];
                    let _ = libc::write(status_pipe[1], msg.as_ptr() as *const libc::c_void, 2);
                    libc::_exit(126);
                }

                if inner_pid == 0 {
                    // === GRANDCHILD (PID 1 inside sandbox) ===
                    if ns_ok {
                        let hostname = b"reactor-sandbox";
                        let _ = libc::sethostname(
                            hostname.as_ptr() as *const libc::c_char,
                            hostname.len(),
                        );
                    }

                    // Set up read-only rootfs jail with private /work, /tmp, /dev, /proc.
                    if ns_ok && enter_isolated_rootfs_raw(mount_plan) {
                        flags |= FLAG_EPHEMERAL_FS;
                    } else {
                        // Fallback cwd if mount isolation could not activate (reported honestly).
                        let _ = libc::chdir(mount_plan.work_src.as_ptr());
                    }

                    // Wire stdio pipes (without CLOEXEC on fds 0/1/2).
                    let _ = libc::dup2(stdin_pipe[0], 0);
                    let _ = libc::dup2(stdout_pipe[1], 1);
                    let _ = libc::dup2(stderr_pipe[1], 2);
                    libc::close(stdin_pipe[0]);
                    libc::close(stdout_pipe[1]);
                    libc::close(stderr_pipe[1]);

                    // Defense-in-depth POSIX resource limits complementing cgroups v2.
                    set_rlimit(libc::RLIMIT_CORE, 0);
                    set_rlimit(libc::RLIMIT_NOFILE, 64);
                    set_rlimit(libc::RLIMIT_FSIZE, fsize_limit);
                    set_rlimit(libc::RLIMIT_CPU, cpu_limit_secs);

                    // Install seccomp-bpf filter immediately before execve.
                    if let Some(prog) = bpf_prog {
                        if apply_compiled_filter_raw(prog) == 0 {
                            flags |= FLAG_SECCOMP;
                        }
                    }

                    // Send telemetry bitmask before execve closes the CLOEXEC pipe.
                    let msg = [flags, 0u8];
                    let _ = libc::write(status_pipe[1], msg.as_ptr() as *const libc::c_void, 2);

                    // Replace image with untrusted target binary/interpreter.
                    libc::execve(prog_c.as_ptr(), argv_ptrs.as_ptr(), env_ptrs.as_ptr());

                    // Only reached if execve itself failed.
                    let fail_msg = [flags | FLAG_EXEC_FAILED, 2u8];
                    let _ = libc::write(
                        status_pipe[1],
                        fail_msg.as_ptr() as *const libc::c_void,
                        2,
                    );
                    libc::close(status_pipe[1]);
                    libc::_exit(127);
                }

                // Shim closes unused stdio/status fds and faithfully forwards grandchild's
                // exit code or terminating signal to parent.
                libc::close(stdin_pipe[0]);
                libc::close(stdout_pipe[1]);
                libc::close(stderr_pipe[1]);
                libc::close(status_pipe[1]);

                let mut status: i32 = 0;
                loop {
                    let rc = libc::waitpid(inner_pid, &mut status, 0);
                    if rc == inner_pid {
                        break;
                    }
                    if rc < 0 && *libc::__errno_location() != libc::EINTR {
                        libc::_exit(125);
                    }
                }
                if libc::WIFSIGNALED(status) {
                    let sig = libc::WTERMSIG(status);
                    // Preserve exact terminating signal (e.g., SIGSYS = 31) via exit status
                    // convention 128 + sig after re-raising default signal fails under PID shim.
                    libc::signal(sig, libc::SIG_DFL);
                    libc::kill(libc::getpid(), sig);
                    libc::_exit(128 + sig);
                }
                libc::_exit(libc::WEXITSTATUS(status));
            }
        }

        // === PARENT ===
        unsafe {
            libc::close(stdin_pipe[0]);
            libc::close(stdout_pipe[1]);
            libc::close(stderr_pipe[1]);
            libc::close(sync_pipe[0]);
            libc::close(status_pipe[1]);
        }

        // Attach shim PID to leaf cgroups v2 node BEFORE releasing the sync gate.
        if let Some(cg) = cgroup {
            if let Err(err) = cg.add_pid(pid as u32) {
                tracing::warn!(pid, error = %err, "failed to attach child pid to cgroup");
            }
        }

        // Release sync gate so child proceeds into namespaces + rootfs + seccomp + execve.
        unsafe {
            let mut f = std::fs::File::from_raw_fd(sync_pipe[1]);
            let _ = f.write_all(&[1u8]);
        }

        // Read telemetry bitmask from grandchild (blocking read completes as soon as execve runs).
        let mut raw = [0u8; 4];
        let mut read_total = 0usize;
        {
            let mut f = unsafe { std::fs::File::from_raw_fd(status_pipe[0]) };
            while read_total < raw.len() {
                match f.read(&mut raw[read_total..]) {
                    Ok(0) => break,
                    Ok(n) => read_total += n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }

        // If grandchild sent a second 2-byte frame, execve failed.
        let (flags, exec_failed, detail_code) = if read_total >= 4 {
            (raw[2], (raw[2] & FLAG_EXEC_FAILED) != 0, raw[3])
        } else if read_total >= 2 {
            (raw[0], (raw[0] & FLAG_EXEC_FAILED) != 0, raw[1])
        } else {
            (0, true, 99)
        };

        Ok(IsolatedChild {
            shim_pid: pid,
            stdin_fd: stdin_pipe[1],
            stdout_fd: stdout_pipe[0],
            stderr_fd: stderr_pipe[0],
            telemetry: SpawnTelemetry {
                namespaces_active: (flags & FLAG_NAMESPACES) != 0,
                ephemeral_fs_active: (flags & FLAG_EPHEMERAL_FS) != 0,
                seccomp_active: (flags & FLAG_SECCOMP) != 0,
                userns_used: (flags & FLAG_USERNS) != 0,
                exec_failed,
                detail_code,
            },
        })
    }

    /// Wait for `shim_pid` with wall-clock deadline; kills with `SIGKILL` if expired.
    pub fn wait_pid_with_timeout(
        shim_pid: i32,
        timeout: Duration,
        on_timeout: impl FnOnce(),
    ) -> (i32, i32, bool, u32) {
        let start = Instant::now();
        let deadline = start + timeout;
        let mut status: i32 = 0;
        let mut timed_out = false;

        loop {
            let rc = unsafe { libc::waitpid(shim_pid, &mut status, libc::WNOHANG) };
            if rc == shim_pid {
                break;
            }
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return (-1, 0, timed_out, start.elapsed().as_millis() as u32);
            }
            if Instant::now() >= deadline {
                timed_out = true;
                on_timeout();
                unsafe {
                    libc::kill(shim_pid, libc::SIGKILL);
                }
                // Reap synchronously after kill.
                let _ = unsafe { libc::waitpid(shim_pid, &mut status, 0) };
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        let elapsed = start.elapsed().as_millis() as u32;
        if libc::WIFSIGNALED(status) {
            let sig = libc::WTERMSIG(status);
            (128 + sig, sig, timed_out, elapsed)
        } else if libc::WIFEXITED(status) {
            let code = libc::WEXITSTATUS(status);
            (code, 0, timed_out, elapsed)
        } else {
            (-1, 0, timed_out, elapsed)
        }
    }

    unsafe fn write_proc_file(path: *const libc::c_char, data: &[u8]) {
        unsafe {
            let fd = libc::open(path, libc::O_WRONLY);
            if fd >= 0 {
                let _ = libc::write(fd, data.as_ptr() as *const libc::c_void, data.len());
                libc::close(fd);
            }
        }
    }

    unsafe fn set_rlimit(resource: libc::__rlimit_resource_t, value: u64) {
        let rl = libc::rlimit {
            rlim_cur: value,
            rlim_max: value,
        };
        unsafe {
            let _ = libc::setrlimit(resource, &rl);
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub mod platform {
    pub fn probe_namespaces_available() -> (bool, String) {
        (
            false,
            format!(
                "Host OS '{}' does not support Linux PID/NET/MNT/IPC/UTS namespaces",
                std::env::consts::OS
            ),
        )
    }
}

pub use platform::probe_namespaces_available;
