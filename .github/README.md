# An Operating System from Scratch in Rust: the code

This is the code for the book **[An Operating System from Scratch in Rust](https://leanpub.com/operatingsystemfromscratchinrust)**.
The book builds `dunlin`, a RISC-V kernel in Rust, from power-on to running BusyBox: printing and panics, interrupts,
memory and Sv39 page tables, tasks, user mode and system calls, processes with fork and exec, a disk and a
filesystem, pipes and a shell, a network card, and enough of the Linux system call interface to run unmodified
BusyBox, vi and wget.

The kernel is in `code/dunlin`. Each chapter's code is a git tag `chNN` (`ch01` to `ch11`), and each chapter has a
folder `code/chNN-*` with a README and a `run.sh` that boots dunlin in QEMU (`-machine virt`) and checks the
output. Every chapter ran on a Mac and on Linux; `results/raw/` holds the outputs the book quotes.

## Getting started

Install QEMU and Rust (https://rustup.rs), then:

```
git clone https://github.com/allthingssecurity/operating-system-from-scratch-in-rust
cd operating-system-from-scratch-in-rust
git checkout ch01
cd code/dunlin
cargo run
```

You should see the firmware's banner and then `hello`; QEMU exits by itself. Chapter 11 downloads BusyBox with
`code/ch11-busybox/get.sh`; BusyBox is not in this repository and keeps its own license (GPLv2).

## License

The code in this repository is under the MIT License (see `LICENSE`). The book's text is not part of this
repository and is not covered by it.
