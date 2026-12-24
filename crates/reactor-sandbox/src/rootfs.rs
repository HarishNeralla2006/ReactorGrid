use std::path::PathBuf;

pub const DEFAULT_WORK_ROOT: &str = "/tmp/reactorgrid";

pub fn configured_work_root() -> PathBuf {
    std::env::var_os("REACTOR_WORK_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_WORK_ROOT))
}

#[cfg(target_os = "linux")]
pub mod platform {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use nix::mount::{MntFlags, MsFlags, mount, umount2};
    use tracing::warn;

    use super::configured_work_root;
    use crate::error::SandboxError;

    /// Per-job ephemeral filesystem workspace with deterministic teardown.
    pub struct EphemeralWorkspace {
        base_dir: PathBuf,
        rootfs_dir: PathBuf,
        work_dir: PathBuf,
        mounted_points: Vec<PathBuf>,
        cleaned: bool,
    }

    impl EphemeralWorkspace {
        pub fn create(job_tag: &str) -> Result<Self, SandboxError> {
            let root = configured_work_root();
            fs::create_dir_all(&root)
                .map_err(|e| SandboxError::io("create reactor work root", e))?;

            let safe_tag: String = job_tag
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let base_dir = root.join(format!("job_{safe_tag}"));
            if base_dir.exists() {
                let _ = fs::remove_dir_all(&base_dir);
            }

            let rootfs_dir = base_dir.join("rootfs");
            let work_dir = rootfs_dir.join("work");
            let tmp_dir = rootfs_dir.join("tmp");
            let proc_dir = rootfs_dir.join("proc");
            let dev_dir = rootfs_dir.join("dev");
            let etc_dir = rootfs_dir.join("etc");

            for d in [&work_dir, &tmp_dir, &proc_dir, &dev_dir, &etc_dir] {
                fs::create_dir_all(d)
                    .map_err(|e| SandboxError::io("create ephemeral rootfs dir", e))?;
            }

            // Prepare read-only system mountpoints (or preserve Debian/Ubuntu usr-merge symlinks).
            for sys_entry in ["/usr", "/bin", "/sbin", "/lib", "/lib64"] {
                let src = Path::new(sys_entry);
                let dst = rootfs_dir.join(sys_entry.trim_start_matches('/'));
                if !src.exists() {
                    continue;
                }
                if let Ok(meta) = fs::symlink_metadata(src) {
                    if meta.file_type().is_symlink() {
                        if let Ok(target) = fs::read_link(src) {
                            let _ = symlink(target, &dst);
                            continue;
                        }
                    }
                }
                let _ = fs::create_dir_all(&dst);
            }

            // Prepare /etc subdirectories/files needed by glibc dynamic linker & Python.
            for etc_item in [
                "/etc/ld.so.cache",
                "/etc/alternatives",
                "/etc/localtime",
                "/etc/python3",
                "/etc/python3.12",
                "/etc/python3.11",
            ] {
                let src = Path::new(etc_item);
                let dst = rootfs_dir.join(etc_item.trim_start_matches('/'));
                if !src.exists() {
                    continue;
                }
                if src.is_dir() {
                    let _ = fs::create_dir_all(&dst);
                } else {
                    if let Some(parent) = dst.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::File::create(&dst);
                }
            }

            // Minimal /dev mount targets (bind-mounted read-only/rw without mknod so rootless works).
            for dev_item in ["/dev/null", "/dev/zero", "/dev/urandom"] {
                let dst = rootfs_dir.join(dev_item.trim_start_matches('/'));
                let _ = fs::File::create(&dst);
            }

            // Put writable permissions on /work and /tmp inside rootfs.
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&work_dir, fs::Permissions::from_mode(0o755));
            let _ = fs::set_permissions(&tmp_dir, fs::Permissions::from_mode(0o1777));

            // Optional old_root slot for pivot_root.
            let _ = fs::create_dir_all(rootfs_dir.join(".old_root"));

            Ok(Self {
                base_dir,
                rootfs_dir,
                work_dir,
                mounted_points: Vec::new(),
                cleaned: false,
            })
        }

        pub fn base_dir(&self) -> &Path {
            &self.base_dir
        }

        pub fn rootfs_dir(&self) -> &Path {
            &self.rootfs_dir
        }

        pub fn work_dir(&self) -> &Path {
            &self.work_dir
        }

        pub fn register_mount(&mut self, point: PathBuf) {
            self.mounted_points.push(point);
        }

        /// Deterministic cleanup: unmount any host-side mounts in reverse order and wipe directory.
        pub fn teardown(&mut self) -> u32 {
            let start = Instant::now();
            if self.cleaned {
                return 0;
            }
            self.cleaned = true;

            for mp in self.mounted_points.drain(..).rev() {
                if let Err(e) = umount2(&mp, MntFlags::MNT_DETACH) {
                    warn!(mount = %mp.display(), error = %e, "umount2 failed during teardown");
                }
            }

            if self.base_dir.exists() {
                if let Err(e) = fs::remove_dir_all(&self.base_dir) {
                    warn!(dir = %self.base_dir.display(), error = %e, "remove_dir_all failed during teardown");
                }
            }

            start.elapsed().as_millis() as u32
        }
    }

    impl Drop for EphemeralWorkspace {
        fn drop(&mut self) {
            if !self.cleaned {
                let _ = self.teardown();
            }
        }
    }

    /// Pre-computed CString mount descriptor prepared in parent before `fork()`
    /// so the child process performs zero heap allocations when setting up its
    /// isolated mount namespace and root filesystem.
    pub struct RootfsMountPlan {
        pub rootfs: CString,
        pub work_src: CString,
        pub work_dst: CString,
        pub tmp_dst: CString,
        pub proc_dst: CString,
        pub dev_dst: CString,
        pub old_root: CString,
        pub work_tmpfs_opts: CString,
        pub tmp_tmpfs_opts: CString,
        pub ro_binds: Vec<(CString, CString)>,
        pub dev_binds: Vec<(CString, CString)>,
        pub target_cwd: CString,
    }

    impl RootfsMountPlan {
        pub fn build(rootfs_dir: &Path, work_dir: &Path, memory_limit_mb: u32) -> Result<Self, SandboxError> {
            let to_c = |p: &Path| {
                CString::new(p.to_string_lossy().as_bytes())
                    .map_err(|e| SandboxError::Rootfs(format!("invalid path: {e}")))
            };
            let to_cs = |s: &str| {
                CString::new(s).map_err(|e| SandboxError::Rootfs(format!("invalid mount str: {e}")))
            };

            let mut ro_binds = Vec::new();
            for entry in [
                "/usr",
                "/bin",
                "/sbin",
                "/lib",
                "/lib64",
                "/etc/ld.so.cache",
                "/etc/alternatives",
                "/etc/localtime",
                "/etc/python3",
                "/etc/python3.12",
                "/etc/python3.11",
            ] {
                let src = Path::new(entry);
                let dst = rootfs_dir.join(entry.trim_start_matches('/'));
                if !src.exists() {
                    continue;
                }
                if let Ok(meta) = fs::symlink_metadata(src) {
                    if meta.file_type().is_symlink() {
                        continue;
                    }
                }
                if dst.exists() {
                    ro_binds.push((to_c(src)?, to_c(&dst)?));
                }
            }

            let mut dev_binds = Vec::new();
            for dev_item in ["/dev/null", "/dev/zero", "/dev/urandom"] {
                let src = Path::new(dev_item);
                let dst = rootfs_dir.join(dev_item.trim_start_matches('/'));
                if src.exists() && dst.exists() {
                    dev_binds.push((to_c(src)?, to_c(&dst)?));
                }
            }

            let work_mb = (memory_limit_mb / 2).clamp(32, 256);
            Ok(Self {
                rootfs: to_c(rootfs_dir)?,
                work_src: to_c(work_dir)?,
                work_dst: to_c(&rootfs_dir.join("work"))?,
                tmp_dst: to_c(&rootfs_dir.join("tmp"))?,
                proc_dst: to_c(&rootfs_dir.join("proc"))?,
                dev_dst: to_c(&rootfs_dir.join("dev"))?,
                old_root: to_c(&rootfs_dir.join(".old_root"))?,
                work_tmpfs_opts: to_cs(&format!("size={work_mb}m,mode=0755"))?,
                tmp_tmpfs_opts: to_cs("size=16m,mode=1777")?,
                ro_binds,
                dev_binds,
                target_cwd: to_cs("/work")?,
            })
        }
    }

    /// Async-signal-safe private mount namespace setup + `pivot_root` (or `chroot` fallback).
    ///
    /// Returns `true` if rootfs jail (`pivot_root`/`chroot` + RO system mounts + fresh `/proc`)
    /// succeeded cleanly.
    ///
    /// # Safety
    /// Only invokes raw libc syscalls with pre-allocated `CString` pointers. Must run
    /// inside an isolated `CLONE_NEWNS` child process before `execve`.
    pub unsafe fn enter_isolated_rootfs_raw(plan: &RootfsMountPlan) -> bool {
        unsafe {
            let root = c"/";
            let none: *const libc::c_void = std::ptr::null();
            let null_str: *const libc::c_char = std::ptr::null();

            // 1. Prevent mount propagation back to host.
            let _ = libc::mount(
                null_str,
                root.as_ptr(),
                null_str,
                (MsFlags::MS_REC | MsFlags::MS_PRIVATE).bits(),
                none,
            );

            // 2. Make rootfs_dir itself a bind-mount point (required for pivot_root).
            if libc::mount(
                plan.rootfs.as_ptr(),
                plan.rootfs.as_ptr(),
                null_str,
                (MsFlags::MS_BIND | MsFlags::MS_REC).bits(),
                none,
            ) != 0
            {
                return false;
            }

            // 3. Bind-mount host toolchains/libraries strictly read-only.
            for (src, dst) in &plan.ro_binds {
                if libc::mount(
                    src.as_ptr(),
                    dst.as_ptr(),
                    null_str,
                    (MsFlags::MS_BIND | MsFlags::MS_REC).bits(),
                    none,
                ) != 0
                {
                    return false;
                }
                let _ = libc::mount(
                    null_str,
                    dst.as_ptr(),
                    null_str,
                    (MsFlags::MS_REMOUNT
                        | MsFlags::MS_BIND
                        | MsFlags::MS_RDONLY
                        | MsFlags::MS_NOSUID
                        | MsFlags::MS_NODEV)
                        .bits(),
                    none,
                );
            }

            // 4. Bind-mount job /work directory read-write (nosuid,nodev).
            if libc::mount(
                plan.work_src.as_ptr(),
                plan.work_dst.as_ptr(),
                null_str,
                MsFlags::MS_BIND.bits(),
                none,
            ) != 0
            {
                return false;
            }
            let _ = libc::mount(
                null_str,
                plan.work_dst.as_ptr(),
                null_str,
                (MsFlags::MS_REMOUNT | MsFlags::MS_BIND | MsFlags::MS_NOSUID | MsFlags::MS_NODEV)
                    .bits(),
                none,
            );

            // 5. Mount size-capped ephemeral tmpfs at /tmp.
            let tmpfs = c"tmpfs";
            let _ = libc::mount(
                tmpfs.as_ptr(),
                plan.tmp_dst.as_ptr(),
                tmpfs.as_ptr(),
                (MsFlags::MS_NOSUID | MsFlags::MS_NODEV).bits(),
                plan.tmp_tmpfs_opts.as_ptr() as *const libc::c_void,
            );

            // 6. Minimal /dev with bind-mounted null/zero/urandom (works rootless without mknod).
            let dev_opts = c"size=1m,mode=0755";
            let _ = libc::mount(
                tmpfs.as_ptr(),
                plan.dev_dst.as_ptr(),
                tmpfs.as_ptr(),
                (MsFlags::MS_NOSUID | MsFlags::MS_NOEXEC).bits(),
                dev_opts.as_ptr() as *const libc::c_void,
            );
            for (src, dst) in &plan.dev_binds {
                // Ensure target file exists inside newly mounted /dev tmpfs.
                let fd = libc::open(dst.as_ptr(), libc::O_CREAT | libc::O_WRONLY, 0o666);
                if fd >= 0 {
                    libc::close(fd);
                }
                let _ = libc::mount(
                    src.as_ptr(),
                    dst.as_ptr(),
                    null_str,
                    MsFlags::MS_BIND.bits(),
                    none,
                );
            }

            // 7. Mount a fresh /proc scoped to the new PID namespace.
            let proc_fs = c"proc";
            let _ = libc::mount(
                proc_fs.as_ptr(),
                plan.proc_dst.as_ptr(),
                proc_fs.as_ptr(),
                (MsFlags::MS_NOSUID | MsFlags::MS_NOEXEC | MsFlags::MS_NODEV).bits(),
                none,
            );

            // 8. Lock rootfs via pivot_root (fall back to chroot if host mount topology rejects it).
            if libc::chdir(plan.rootfs.as_ptr()) != 0 {
                return false;
            }
            let pivot_ok = libc::syscall(
                libc::SYS_pivot_root,
                c".".as_ptr(),
                c".old_root".as_ptr(),
            ) == 0;

            if pivot_ok {
                let _ = libc::chdir(c"/".as_ptr());
                let _ = libc::umount2(c"/.old_root".as_ptr(), MntFlags::MNT_DETACH.bits());
                let _ = libc::rmdir(c"/.old_root".as_ptr());
            } else if libc::chroot(plan.rootfs.as_ptr()) != 0 {
                return false;
            }

            // 9. Enter /work and best-effort make root mount read-only.
            if libc::chdir(plan.target_cwd.as_ptr()) != 0 {
                return false;
            }
            let _ = libc::mount(
                null_str,
                c"/".as_ptr(),
                null_str,
                (MsFlags::MS_REMOUNT | MsFlags::MS_BIND | MsFlags::MS_RDONLY).bits(),
                none,
            );

            true
        }
    }

    // Keep nix::mount referenced cleanly for future host-side tmpfs support.
    #[allow(dead_code)]
    pub fn try_mount_host_tmpfs(target: &Path, size_mb: u32) -> Result<(), SandboxError> {
        let opts = format!("size={size_mb}m,mode=0755,nosuid,nodev");
        mount(
            Some("tmpfs"),
            target,
            Some("tmpfs"),
            MsFlags::MS_NOSUID | MsFlags::MS_NODEV,
            Some(opts.as_str()),
        )
        .map_err(|e| SandboxError::Rootfs(format!("mount tmpfs {}: {e}", target.display())))
    }
}

#[cfg(not(target_os = "linux"))]
pub mod platform {
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use crate::error::SandboxError;

    pub struct EphemeralWorkspace {
        base_dir: PathBuf,
        work_dir: PathBuf,
        cleaned: bool,
    }

    impl EphemeralWorkspace {
        pub fn create(job_tag: &str) -> Result<Self, SandboxError> {
            let safe_tag: String = job_tag
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let base_dir = std::env::temp_dir().join("reactorgrid").join(format!("job_{safe_tag}"));
            let work_dir = base_dir.join("work");
            std::fs::create_dir_all(&work_dir)
                .map_err(|e| SandboxError::io("create temp work dir", e))?;
            Ok(Self {
                base_dir,
                work_dir,
                cleaned: false,
            })
        }

        pub fn base_dir(&self) -> &Path {
            &self.base_dir
        }

        pub fn work_dir(&self) -> &Path {
            &self.work_dir
        }

        pub fn teardown(&mut self) -> u32 {
            let start = Instant::now();
            if self.cleaned {
                return 0;
            }
            self.cleaned = true;
            let _ = std::fs::remove_dir_all(&self.base_dir);
            start.elapsed().as_millis() as u32
        }
    }

    impl Drop for EphemeralWorkspace {
        fn drop(&mut self) {
            if !self.cleaned {
                let _ = self.teardown();
            }
        }
    }
}

pub use platform::EphemeralWorkspace;
