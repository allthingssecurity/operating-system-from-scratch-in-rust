// Cargo runs this small program on your computer before it compiles the
// kernel. It hands our linker script to the linker, and (chapter 7)
// builds the user programs. Chapter 8: the kernel no longer carries
// them; they go into target/files/bin, next to a copy of files/, the
// folder that mkfs turns into a disk image.
use std::{env, fs, path::Path, process::Command};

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

    let files = workspace.join("target/files");
    let _ = fs::remove_dir_all(&files);
    copy(&workspace.join("files"), &files);
    fs::create_dir_all(files.join("bin")).unwrap();
    // Chapter 9: an empty /tmp, for the shell's `> /tmp/x`.
    fs::create_dir_all(files.join("tmp")).unwrap();
    for entry in fs::read_dir(&bins).unwrap() {
        let path = entry.unwrap().path();
        let bytes = fs::read(&path).unwrap_or_default();
        // Only the programs: ELF files (cargo leaves other files here).
        if path.is_file() && bytes.starts_with(b"\x7fELF") {
            fs::write(files.join("bin").join(path.file_name().unwrap()), bytes)
                .unwrap();
        }
    }
    println!("cargo:rerun-if-changed=../files");
}

/// Copy the folder `from` to `to`, with everything in it.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &dest);
        } else {
            fs::copy(&path, &dest).unwrap();
        }
    }
}
