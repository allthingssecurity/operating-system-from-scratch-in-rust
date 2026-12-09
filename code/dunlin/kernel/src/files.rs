//! A pretend disk: the user programs' ELF files, built by build.rs and
//! copied into the kernel image as byte arrays, each with a name. exec
//! looks a name up here. There is no disk yet; this table is all.

macro_rules! program {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!(env!("USER_PROGRAMS"), "/", $name)),
        )
    };
}

pub static PROGRAMS: [(&str, &[u8]); 5] = [
    program!("init"),
    program!("args"),
    program!("tree"),
    program!("nothing"),
    program!("cost"),
];

/// The file called `name`, if there is one: its name and its bytes.
pub fn find(name: &[u8]) -> Option<(&'static str, &'static [u8])> {
    PROGRAMS.iter().find(|(n, _)| n.as_bytes() == name).copied()
}
