//! dsh, dunlin's shell. It prints a prompt, reads a line, splits it
//! into words, and runs it: commands joined by `|`, each with an
//! optional `< file` and `> file`. Every command is a child made with
//! fork; dup3 points its descriptors 0 and 1 at a pipe or a file; exec
//! starts the program; the shell waits for them all. `dsh leak` runs
//! the first version, which had chapter 9's bug: it kept the write
//! ends of its pipes.

#![no_std]
#![no_main]

use core::ffi::CStr;
use user::{
    Args, Lines, O_CREAT, O_TRUNC, O_WRONLY, close, dup3, eprintln, exec, exit,
    fork, open, pipe, print, wait,
};

const MAX_WORDS: usize = 16;
const MAX_CMDS: usize = 4;

/// One command of a pipeline: its words, and where its input and
/// output go if not to the pipe or the console.
#[derive(Clone, Copy, Default)]
struct Cmd<'a> {
    argv: [Option<&'a CStr>; MAX_WORDS],
    argc: usize,
    input: Option<&'a CStr>,
    output: Option<&'a CStr>,
}

#[unsafe(no_mangle)]
fn main(args: Args) -> i32 {
    let leak = args.len() > 1 && args.get(1) == "leak";
    let mut input = Lines::new(0);
    loop {
        print!("dunlin$ ");
        let mut line = [0u8; 256];
        let Some(l) = input.next(&mut line[..255]) else {
            return 0; // Ctrl-D: the end of the input
        };
        let len = l.len();
        let mut words = [0u8; 512];
        let mut cmds = [Cmd::default(); MAX_CMDS];
        match parse(&line[..len], &mut words, &mut cmds) {
            Ok(0) => {}
            Ok(n) => run(&cmds[..n], leak),
            Err(e) => eprintln!("dsh: {e}"),
        }
    }
}

/// Split `line` into words, copying each into `store` with a 0 after
/// it (exec wants C strings), and group them into commands. `|`, `<`
/// and `>` are words of their own, spaces or not. Returns how many
/// commands there are.
fn parse<'a>(
    line: &[u8],
    store: &'a mut [u8],
    cmds: &mut [Cmd<'a>],
) -> Result<usize, &'static str> {
    // First pass: words into `store`, as (start, end) ranges.
    let mut ranges = [(0, 0); 3 * MAX_WORDS];
    let (mut n, mut at, mut i) = (0, 0, 0);
    while i < line.len() {
        let special = |b: u8| matches!(b, b'|' | b'<' | b'>');
        if line[i] == b' ' {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        if !special(line[start]) {
            while i < line.len() && line[i] != b' ' && !special(line[i]) {
                i += 1;
            }
        }
        let word = &line[start..i];
        if n == ranges.len() || at + word.len() + 1 > store.len() {
            return Err("line too long");
        }
        store[at..at + word.len()].copy_from_slice(word);
        store[at + word.len()] = 0;
        ranges[n] = (at, at + word.len() + 1);
        at += word.len() + 1;
        n += 1;
    }
    // Second pass: the words, read as C strings, into commands.
    let store: &'a [u8] = store;
    let word = |k: usize| {
        let (s, e) = ranges[k];
        CStr::from_bytes_with_nul(&store[s..e]).unwrap()
    };
    let mut c = 0;
    let mut k = 0;
    while k < n {
        let w = word(k);
        match w.to_bytes() {
            b"|" => {
                if cmds[c].argc == 0 || c + 1 == cmds.len() {
                    return Err("bad pipeline");
                }
                c += 1;
            }
            b"<" | b">" => {
                let Some(file) = (k + 1 < n).then(|| word(k + 1)) else {
                    return Err("missing file name");
                };
                if w.to_bytes() == b"<" {
                    cmds[c].input = Some(file);
                } else {
                    cmds[c].output = Some(file);
                }
                k += 1;
            }
            _ => {
                let cmd = &mut cmds[c];
                if cmd.argc == MAX_WORDS - 1 {
                    return Err("too many words");
                }
                cmd.argv[cmd.argc] = Some(w);
                cmd.argc += 1;
            }
        }
        k += 1;
    }
    if n == 0 {
        return Ok(0);
    }
    if cmds[c].argc == 0 {
        return Err("bad pipeline");
    }
    Ok(c + 1)
}

/// Run a pipeline: one child per command, each reading the pipe the
/// one before it writes. Then wait for every child. With `leak`, the
/// shell keeps its copy of each write end (section 9.7's bug).
fn run(cmds: &[Cmd], leak: bool) {
    if cmds.len() == 1 && cmds[0].argv[0].unwrap() == c"exit" {
        exit(0);
    }
    let mut from_before: Option<usize> = None; // the last pipe's read end
    for (i, cmd) in cmds.iter().enumerate() {
        let to_next = if i + 1 < cmds.len() {
            match pipe() {
                Ok(ends) => Some(ends),
                Err(e) => {
                    eprintln!("dsh: pipe: error {e}");
                    break;
                }
            }
        } else {
            None
        };
        if fork() == 0 {
            child(cmd, from_before, to_next); // never returns
        }
        // The shell keeps no end of any pipe: the children have them.
        if let Some(r) = from_before {
            close(r);
        }
        if let Some((r, w)) = to_next {
            if !leak {
                close(w); // the reader sees the end only when this goes
            }
            from_before = Some(r);
        }
    }
    while wait().is_ok() {} // every child, until none is left
}

/// In the child: put the pipes and files on 0 and 1, then exec.
fn child(cmd: &Cmd, input: Option<usize>, output: Option<(usize, usize)>) -> ! {
    if let Some(r) = input {
        dup3(r, 0); // read from the pipe before us
        close(r);
    }
    if let Some((r, w)) = output {
        dup3(w, 1); // write into the pipe after us
        close(w);
        close(r); // the next command reads it, not us
    }
    if let Some(file) = cmd.input {
        redirect(file, 0, 0);
    }
    if let Some(file) = cmd.output {
        redirect(file, 1, O_WRONLY | O_CREAT | O_TRUNC);
    }
    let mut argv = [c""; MAX_WORDS];
    for (slot, w) in argv.iter_mut().zip(&cmd.argv[..cmd.argc]) {
        *slot = w.unwrap();
    }
    let name = argv[0];
    // A name without '/' is a program in /bin.
    let mut path = [0u8; 64];
    let path = if name.to_bytes().contains(&b'/') {
        name
    } else {
        let n = name.to_bytes().len().min(path.len() - 6);
        path[..5].copy_from_slice(b"/bin/");
        path[5..5 + n].copy_from_slice(&name.to_bytes()[..n]);
        CStr::from_bytes_until_nul(&path).unwrap()
    };
    let err = exec(path, &argv[..cmd.argc]);
    eprintln!(
        "dsh: {}: cannot run it (error {err})",
        name.to_str().unwrap_or("?")
    );
    exit(127)
}

/// Open `file` and make descriptor `fd` stand for it.
fn redirect(file: &CStr, fd: usize, flags: usize) {
    let f = open(file, flags);
    if f < 0 {
        let name = file.to_str().unwrap_or("?");
        eprintln!("dsh: {name}: cannot open it (error {f})");
        exit(1);
    }
    if f as usize != fd {
        dup3(f as usize, fd);
        close(f as usize);
    }
}
