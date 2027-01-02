//! `nuclear run` and `nuclear join`, as a person types them.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Output, Stdio};

const NUCLEAR: &str = env!("CARGO_BIN_EXE_nuclear");
const MODULE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/pi-spike1.wasm");
const PI_HEX: &str = "243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89";

/// Kills the process if the test fails before the end.
struct Proc(Child);

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn nuclear(args: &[&str]) -> Output {
    Command::new(NUCLEAR).args(args).output().unwrap()
}

/// What a failed command says.
fn refused(args: &[&str]) -> String {
    let o = nuclear(args);
    assert!(!o.status.success(), "{args:?}");
    assert!(o.stdout.is_empty(), "{args:?}");
    String::from_utf8(o.stderr).unwrap()
}

#[test]
fn alone_the_result_only_on_stdout() {
    let o = nuclear(&["run", MODULE, "0..2000", "--channels", "3", "--announce", "127.0.0.1"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8(o.stdout).unwrap();
    // 1,000 bytes of digits, 16 of digests, and the end of the line.
    assert_eq!(out.len(), 2 * 1016 + 1);
    assert!(out.starts_with(PI_HEX));
}

#[test]
fn joined_by_its_link() {
    let file = std::env::temp_dir().join(format!("nuclear-cli-{}", std::process::id()));
    let args = ["run", MODULE, "0..6000", "--channels", "1", "--announce", "127.0.0.1", "--out"];
    let mut c = Command::new(NUCLEAR).args(args).arg(&file).stderr(Stdio::piped()).spawn().unwrap();
    let mut err = BufReader::new(c.stderr.take().unwrap());
    let mut run = Proc(c);
    let mut link = String::new();
    while !link.contains(" join nuclear:") {
        link.clear();
        assert!(err.read_line(&mut link).unwrap() > 0, "no link");
    }
    let link = link.trim().rsplit(' ').next().unwrap().to_string();

    let o = nuclear(&["join", &link, "--channels", "1"]);
    let said = String::from_utf8(o.stderr).unwrap();
    assert!(o.status.success(), "{said}");
    assert!(said.contains("Finished: this machine returned "), "{said}");
    assert!(!said.contains(" returned 0 results"), "{said}");

    let mut rest = String::new();
    err.read_to_string(&mut rest).unwrap();
    assert!(run.0.wait().unwrap().success(), "{rest}");
    assert!(rest.contains("with 1 other machine."), "{rest}");
    let result = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert_eq!(result.len(), 3000 + 16);
    assert_eq!(nuclear_core::hex(&result[..32]), PI_HEX);

    // The computation is over: the same link says so at once.
    assert!(refused(&["join", &link]).contains("cannot reach the source"));
    assert!(refused(&["join", &link[..link.len() - 2]]).contains("incomplete or altered"));
}

#[test]
fn mistakes_say_what_to_type() {
    for (args, said) in [
        (&["run"][..], "nuclear run fixtures/pi-spike1.wasm 0..2000"),
        (&["run", MODULE, "2000"], "write <from>..<to>"),
        (&["run", MODULE, "5..5"], "empty range"),
        (&["run", "nope.wasm", "0..10"], "cannot read nope.wasm"),
        (&["run", MODULE, "0..10", "--ouput", "x"], "unknown option --ouput"),
        (&["run", MODULE, "0..2000", "--fuel", "1000"], "raise --fuel"),
        // π by pairs of digits: odd slices would silently give another result.
        (&["run", MODULE, "0..2000", "--slice", "3"], "try another --slice"),
        (&["join"], "nuclear join <link>"),
        (&["rnu"], "nuclear help"),
    ] {
        let e = refused(args);
        assert!(e.contains(said), "{args:?}: {e}");
    }
    let help = nuclear(&["help"]);
    assert!(help.status.success() && help.stdout.starts_with(b"Nuclear"));
    assert_eq!(help.stdout, nuclear(&["run", "--help"]).stdout);
}
