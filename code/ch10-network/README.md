# Chapter 10: A network card

- `run.sh` repeats every run the chapter quotes, in order, and ends with `ch10: OK`: one ARP frame made by hand
  (`--features frame-demo`), three pings of the gateway (`--features ping`), `fetch` from a web server on this
  computer, `httpd` answering `curl` through port 8080, the `sys` trace of one request, the self-tests, and five
  boots each of `load.py` against `httpd -q` in the debug and release builds. Ports 8080 and 8000 on this computer
  must be free.
- `session.sh PROFILE FEATURES LINE...` boots dunlin with a fresh disk and the network card on QEMU's user network
  (this computer's port `HOST_PORT`, default 8080, forwarded to the machine's port 80) and types each LINE after the
  prompt, as chapter 9's does. `@wait REGEX` waits for a console line; `@host CMD` runs CMD on this computer (output
  in `code/dunlin/target/host.log`); `@sleep S`, `@raw TEXT` and `@stop` as in chapter 9.
- `load.py [URL] [N]` (Python's standard library only) asks for URL N times, one request after the other, and
  prints requests per second and the latency's median, minimum, 90th percentile and maximum.

By hand, from `code/dunlin/`: `cargo build`, make the disk as in chapter 8
(`cd ../dunlin-host && cargo run -- ../dunlin/target/disk.img ../dunlin/target/files`), then `cargo run` and type
`httpd` at `dunlin$ `. In another terminal: `curl -i http://localhost:8080/`, or
`python3 ../ch10-network/load.py http://localhost:8080/ 200` (start the server with `httpd -q` for that). For
`fetch`, first start a web server on this computer that dunlin can reach as 10.0.2.2:
`python3 -m http.server 8000 --bind 127.0.0.1 -d SOME_FOLDER`, then `fetch 10.0.2.2 8000 /a-file-in-that-folder`.

smoltcp 0.14.0 (`code/lab/env.sh`, `SMOLTCP`) comes from crates.io the first time cargo builds the kernel.

Machine: your own Mac or Linux machine, with QEMU and the Rust toolchain from chapter 1. dunlin's code is in
`code/dunlin/`, at tag `ch10`.
