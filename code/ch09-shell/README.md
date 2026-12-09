# Chapter 9: Files, pipes and a shell

- `run.sh` repeats every run the chapter quotes, in order, and ends with `ch09: OK`: the line editor, a shell
  session (`ls`, `cat`, `>` and `<`, pipelines), the `sys` and `pipe` traces, the hang of `dsh leak` with Ctrl-P's
  process list, the self-tests, and five boots each of `producer 16 | consumer` in the debug and release builds.
- `session.sh PROFILE FEATURES LINE...` boots dunlin with a fresh disk (chapter 8's mkfs) and types each LINE into
  the shell after its prompt, the way a person would; `@sleep S`, `@raw TEXT` and `@stop` are for the hang.

To use the shell yourself, from `code/dunlin/`: `cargo build`, then make the disk as in chapter 8
(`cd ../dunlin-host && cargo run -- ../dunlin/target/disk.img ../dunlin/target/files`), then `cargo run`. Type
commands at `dunlin$ `; `exit` or Ctrl-D stops the machine, Ctrl-P prints the process list.

Machine: your own Mac or Linux machine, with QEMU and the Rust toolchain from chapter 1. dunlin's code is in
`code/dunlin/`, at tag `ch09`.
