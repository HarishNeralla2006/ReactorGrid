use std::path::Path;
use std::time::Duration;

use crate::types::Language;

/// Specification describing how each supported language compiles and executes
/// inside the isolated rootfs (`/work`).
#[derive(Debug, Clone)]
pub struct LanguagePipeline {
    pub language: Language,
    pub source_file: &'static str,
    pub compile_timeout: Option<Duration>,
    pub compile_memory_mb: u32,
    pub compile_program: Option<&'static str>,
    pub compile_args: Vec<String>,
    pub exec_program: &'static str,
    pub exec_args: Vec<String>,
}

impl LanguagePipeline {
    pub fn for_language(language: Language, requested_memory_mb: u32) -> Self {
        match language {
            Language::Cpp => Self {
                language,
                source_file: "main.cpp",
                compile_timeout: Some(Duration::from_secs(5)),
                // Compilers need modest overhead above tiny runtime caps (e.g. 64MB test).
                compile_memory_mb: requested_memory_mb.clamp(256, 768),
                compile_program: Some("g++"),
                compile_args: vec![
                    "-O2".into(),
                    "-std=c++20".into(),
                    "-pipe".into(),
                    "main.cpp".into(),
                    "-o".into(),
                    "main".into(),
                ],
                exec_program: "/work/main",
                exec_args: vec!["./main".into()],
            },
            Language::Rust => Self {
                language,
                source_file: "main.rs",
                compile_timeout: Some(Duration::from_secs(10)),
                compile_memory_mb: requested_memory_mb.clamp(512, 1_024),
                compile_program: Some("rustc"),
                compile_args: vec![
                    "-O".into(),
                    "main.rs".into(),
                    "-o".into(),
                    "main".into(),
                ],
                exec_program: "/work/main",
                exec_args: vec!["./main".into()],
            },
            Language::Python => Self {
                language,
                source_file: "main.py",
                compile_timeout: None,
                compile_memory_mb: 0,
                compile_program: None,
                compile_args: Vec::new(),
                exec_program: "/usr/bin/python3",
                exec_args: vec!["python3".into(), "-I".into(), "-S".into(), "main.py".into()],
            },
        }
    }

    pub fn write_source(&self, work_dir: &Path, source_code: &str) -> std::io::Result<()> {
        std::fs::write(work_dir.join(self.source_file), source_code)
    }
}
