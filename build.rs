use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=ASSH_EMBED_LINUX_X86_64");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("agent_payloads.rs");
    let source = match env::var_os("ASSH_EMBED_LINUX_X86_64") {
        Some(path) => {
            let path = fs::canonicalize(path)
                .expect("ASSH_EMBED_LINUX_X86_64 must point to the Linux agent binary");
            let header = fs::read(&path).expect("read embedded agent");
            assert!(
                header.starts_with(b"\x7fELF"),
                "embedded Linux agent must be ELF"
            );
            println!("cargo:rerun-if-changed={}", path.display());
            format!(
                "pub const LINUX_X86_64: Option<&[u8]> = Some(include_bytes!({:?}));",
                path
            )
        }
        None => "pub const LINUX_X86_64: Option<&[u8]> = None;".into(),
    };
    fs::write(output, source).unwrap();
}
