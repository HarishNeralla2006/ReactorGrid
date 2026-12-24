/// Syscalls explicitly denied by the ReactorGrid seccomp-bpf filter.
///
/// The filter is applied immediately prior to `execve` of untrusted binaries/interpreters
/// with `PR_SET_NO_NEW_PRIVS` enabled and `SeccompAction::KillProcess` (`SIGSYS`, signal 31).
pub const BLOCKED_SYSCALL_NAMES: &[&str] = &[
    "socket",
    "connect",
    "bind",
    "listen",
    "accept",
    "accept4",
    "sendto",
    "recvfrom",
    "mount",
    "umount2",
    "ptrace",
    "process_vm_readv",
    "process_vm_writev",
    "reboot",
    "kexec_load",
    "init_module",
    "finit_module",
    "chroot",
    "pivot_root",
    "setuid",
    "setgid",
    "bpf",
    "io_uring_setup",
    "keyctl",
];

#[cfg(target_os = "linux")]
pub mod platform {
    use std::collections::BTreeMap;
    use std::fs;

    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, SeccompRule, TargetArch};

    use crate::error::SandboxError;

    pub fn current_target_arch() -> Result<TargetArch, SandboxError> {
        #[cfg(target_arch = "x86_64")]
        {
            Ok(TargetArch::x86_64)
        }
        #[cfg(target_arch = "aarch64")]
        {
            Ok(TargetArch::aarch64)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            Err(SandboxError::Seccomp(format!(
                "unsupported architecture for seccomp-bpf: {}",
                std::env::consts::ARCH
            )))
        }
    }

    pub fn probe_seccomp_available() -> (bool, String) {
        if current_target_arch().is_err() {
            return (
                false,
                format!("Unsupported CPU arch: {}", std::env::consts::ARCH),
            );
        }
        let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
        let has_seccomp = status.lines().any(|line| line.starts_with("Seccomp:"));
        if !has_seccomp {
            return (
                false,
                "Kernel /proc/self/status does not expose Seccomp support".to_string(),
            );
        }
        match compile_sandbox_filter() {
            Ok(_) => (
                true,
                format!(
                    "seccomp-bpf ({}) ready; {} syscalls blocked via KillProcess (SIGSYS)",
                    std::env::consts::ARCH,
                    super::BLOCKED_SYSCALL_NAMES.len()
                ),
            ),
            Err(e) => (false, format!("seccomp-bpf compile check failed: {e}")),
        }
    }

    /// Compile the architecture-aware BPF program in the parent before `fork()`.
    ///
    /// Keeping compilation ahead of `fork()` ensures the child only invokes
    /// async-signal-safe `prctl` syscalls prior to `execve`.
    pub fn compile_sandbox_filter() -> Result<BpfProgram, SandboxError> {
        let arch = current_target_arch()?;
        let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();

        let denied_syscalls: &[i64] = &[
            libc::SYS_socket,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept,
            libc::SYS_accept4,
            libc::SYS_sendto,
            libc::SYS_recvfrom,
            libc::SYS_mount,
            libc::SYS_umount2,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_reboot,
            libc::SYS_kexec_load,
            libc::SYS_init_module,
            libc::SYS_finit_module,
            libc::SYS_chroot,
            libc::SYS_pivot_root,
            libc::SYS_setuid,
            libc::SYS_setgid,
            libc::SYS_bpf,
            libc::SYS_io_uring_setup,
            libc::SYS_keyctl,
        ];

        for &nr in denied_syscalls {
            // Empty rule vector matches the syscall unconditionally.
            rules.insert(nr, Vec::new());
        }

        let filter = SeccompFilter::new(
            rules,
            SeccompAction::Allow,
            SeccompAction::KillProcess,
            arch,
        )
        .map_err(|e| SandboxError::Seccomp(format!("build seccomp filter: {e}")))?;

        filter
            .try_into()
            .map_err(|e| SandboxError::Seccomp(format!("compile seccomp BPF: {e}")))
    }

    /// Async-signal-safe installation of `PR_SET_NO_NEW_PRIVS` + compiled BPF filter.
    ///
    /// # Safety
    /// Must only be called in the sandboxed child process immediately before `execve`.
    pub unsafe fn apply_compiled_filter_raw(prog: &[seccompiler::sock_filter]) -> i32 {
        const _: () = assert!(
            std::mem::size_of::<seccompiler::sock_filter>()
                == std::mem::size_of::<libc::sock_filter>()
        );
        unsafe {
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                return -1;
            }
            let fprog = libc::sock_fprog {
                len: prog.len() as u16,
                filter: prog.as_ptr() as *mut libc::sock_filter,
            };
            if libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &fprog as *const libc::sock_fprog,
                0,
                0,
            ) != 0
            {
                return -2;
            }
            0
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub mod platform {
    pub fn probe_seccomp_available() -> (bool, String) {
        (
            false,
            format!(
                "Host OS '{}' does not support Linux seccomp-bpf",
                std::env::consts::OS
            ),
        )
    }
}

pub use platform::probe_seccomp_available;
