use std::path::PathBuf;
use std::process::Command;

fn system_protoc_available() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("PROTOC") {
        let p = PathBuf::from(explicit);
        if p.exists() {
            return Some(p);
        }
    }
    let bin = if cfg!(windows) { "protoc.exe" } else { "protoc" };
    if Command::new(bin).arg("--version").output().is_ok() {
        return Some(PathBuf::from(bin));
    }
    None
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=proto/reactor.proto");

    let mut prost_config = prost_build::Config::new();
    if system_protoc_available().is_none() {
        let vendored = protoc_bin_vendored::protoc_bin_path()?;
        prost_config.protoc_executable(vendored);
    }

    tonic_prost_build::configure()
        .build_server(true)
        .build_client(true)
        .compile_with_config(prost_config, &["proto/reactor.proto"], &["proto"])?;
    Ok(())
}
