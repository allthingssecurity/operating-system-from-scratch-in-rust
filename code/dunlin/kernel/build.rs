// Cargo runs this small program on your computer before it compiles the
// kernel. It hands our linker script to the linker, and (chapter 7)
// builds the user programs that the kernel carries inside its image.
use std::{env, path::Path, process::Command};

fn main() {
    let dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=-T{dir}/linker.ld");
    println!("cargo:rerun-if-changed=linker.ld");

    // A second cargo, for the `user` crate, with its own target folder:
    // the one we run in is locked until this script ends.
    let workspace = Path::new(&dir).parent().unwrap();
    let out = workspace.join("target/user");
    let release = env::var("PROFILE").unwrap() == "release";
    let mut cargo = Command::new(env::var("CARGO").unwrap());
    cargo.current_dir(workspace);
    cargo.args(["build", "--quiet", "-p", "user", "--bins"]);
    cargo.arg("--target-dir").arg(&out);
    if release {
        cargo.arg("--release");
    }
    // Settings meant for the kernel's own build stay out of this one.
    cargo.env_remove("CARGO_ENCODED_RUSTFLAGS");
    cargo.env_remove("RUSTC_WORKSPACE_WRAPPER");
    let ok = cargo.status().expect("cargo for the user programs");
    assert!(ok.success(), "the user programs did not build");

    let bins = out.join("riscv64gc-unknown-none-elf").join(if release {
        "release"
    } else {
        "debug"
    });
    println!("cargo:rustc-env=USER_PROGRAMS={}", bins.display());
    println!("cargo:rerun-if-changed=../user");
}
