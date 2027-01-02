//! `nuclear run` and `nuclear join`: a whole reaction with two commands, written for a
//! person. Progress and messages go to stderr, the result alone to stdout. The lines that
//! scripts read are those of `source` and `gluon`.
//!
//! `run` is a source plus a gluon in the same process. A source alone never computes fresh
//! nucleons, only the votes nobody else can give (§ 5.1): the local gluon does the work, on
//! every core. Star only: no cascade, no private mode.
//!
//! The link is the key: it is never announced by multicast, and without it nobody can name
//! the reaction (random nonce in its id, which `Hello` must give). So whoever holds it was
//! invited, and is checked like a member of a private network (§ 5.5): no trial period,
//! `p` = 0.5%. With the 300 checked results of a public newcomer, this machine would
//! recompute everything and a second one would bring nothing.
//!
//! `join` reads the photon of a `nuclear:` link and serves its source, at the addresses of
//! the link: no multicast needed.

use std::io::IsTerminal;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nuclear_core::scheduler::{Registry, Scheduler, Voter};
use nuclear_core::{ABI, Mode, Nucleon, Outcome, PeerId, Photon, Reaction, ReactionInfo, Role, hash, hex};
use nuclear_exec::{Channels, OUTPUT_MAX, Runtime};
use nuclear_net::photon::PORT;
use nuclear_net::{Identity, check};
use wasmtime::Module;

use crate::gluon::{self, Cheat, Issue};
use crate::node::{self, FANOUT, Human, Node};
use crate::{Args, Error, PRIVATE_P_PPM, source};

pub const HELP: &str = "\
Nuclear: one big computation, shared between your machines.

  nuclear run <module.wasm> <from>..<to>   compute a range on this machine, and on
                                           every machine that joins
      --out <file>      write the raw result to a file (default: hexadecimal, on stdout)
      --channels <n>    cores to use (default: all)
      --slice <n>       smallest slice (default: about a thousandth of the range,
                        rounded up to a power of two, at least 2)
      --slice-max <n>   largest slice (default: 16 times the smallest)
      --fuel <n>        instructions allowed for the smallest slice (default: 10^12)
      --announce <ip>   address to put in the link (default: the local network's)
      --listen <ip:port>  where to wait for other machines (default: any free port)

  nuclear join <link>                      lend this machine to a computation: the link
                                           is the one `nuclear run` prints
      --channels <n>    cores to lend (default: all)

  nuclear help                             this text

Example:
  nuclear run fixtures/pi-spike1.wasm 0..2000

Fine control: nuclear source, gluon, coordinator, relay, id, network. Their options:
  https://github.com/opcode-fr/nuclear/blob/main/crates/nuclear-node/src/main.rs
";

/// Grains of a range by default: small enough for the 60 s lease of a long computation,
/// few enough to stay cheap; adaptive slices assemble them (§ 4.4).
const GRAINS: u64 = 1024;
/// Memory pages allowed to a nucleon: the most a gluon accepts.
const MEM_MAX: u32 = 1024;
/// Fuel of each execution of [`check_module`]: a few seconds at most.
const CHECK_FUEL: u64 = 4_000_000_000;
/// Waits between two attempts to find a lost source again.
const RETRIES: [u64; 5] = [1, 2, 4, 8, 16];

/// Positional arguments and options in any order; every option takes a value.
fn parse(raw: &[String], known: &[&str]) -> Result<(Vec<String>, Args), Error> {
    let (mut words, mut options) = (Vec::new(), Vec::new());
    let mut it = raw.iter();
    while let Some(a) = it.next() {
        let Some(k) = a.strip_prefix("--") else {
            words.push(a.clone());
            continue;
        };
        if !known.contains(&k) {
            return Err(format!("unknown option {a} (see: nuclear help)").into());
        }
        let v = it.next().filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{a} needs a value"))?;
        options.extend([a.clone(), v.clone()]);
    }
    Ok((words, Args::read(&options)?))
}

fn range(s: &str) -> Result<(u64, u64), Error> {
    let r = s.split_once("..").and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
    match r {
        Some((a, b)) if a < b => Ok((a, b)),
        Some(_) => Err(format!("empty range {s}: the end is excluded and must be larger than the start").into()),
        None => Err(format!("\"{s}\" is not a range: write <from>..<to>, for example 0..2000").into()),
    }
}

/// Power of two: a module may accept only some boundaries (two digits of π per byte).
fn default_slice(a: u64, b: u64) -> u64 {
    (b - a).div_ceil(GRAINS).checked_next_power_of_two().unwrap_or(1 << 63).max(2)
}

fn cores(a: &Args) -> Result<usize, Error> {
    let all = std::thread::available_parallelism().map_or(1, |n| n.get());
    Ok(a.number("channels", all)?.clamp(1, gluon::CHANNELS_MAX))
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// A message for the person, over the progress line if there is one.
pub fn say(m: &str) {
    match std::io::stderr().is_terminal() {
        true => eprintln!("\r{m:<60}"),
        false => eprintln!("{m}"),
    }
}

/// The command to copy on the other machines; the program as it was typed here, unless its
/// place is special to this machine.
pub fn invite(p: &Photon) {
    let me = std::env::args()
        .next()
        .filter(|p| !p.contains(char::is_whitespace) && !Path::new(p).is_absolute())
        .unwrap_or("nuclear".into());
    say(&format!("To add a machine of the same network, run there:\n\n  {me} join {}\n", nuclear_core::link(p)));
}

pub fn run(raw: &[String]) -> Result<(), Error> {
    let known = ["out", "channels", "slice", "slice-max", "fuel", "announce", "listen"];
    let (words, a) = parse(raw, &known)?;
    let [file, span] = &words[..] else {
        return Err("usage: nuclear run <module.wasm> <from>..<to>, for example:\n  \
                    nuclear run fixtures/pi-spike1.wasm 0..2000"
            .into());
    };
    let (from, to) = range(span)?;
    let out = a.text("out").map(Path::new);
    if let Some(d) = out.and_then(Path::parent).filter(|d| !d.as_os_str().is_empty() && !d.is_dir()) {
        return Err(format!("--out: no directory {}", d.display()).into());
    }
    let c = cores(&a)?;
    let bytes = std::fs::read(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    let module_id = hash(&bytes);
    let runtime = Arc::new(Runtime::new()?);
    let module = runtime.load(&module_id, &bytes).map_err(|e| format!("{file}: {e}"))?;

    let id = Arc::new(Identity::generate()?);
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    let slice = a.number("slice", default_slice(from, to))?;
    let reaction = Reaction {
        source: id.peer_id(),
        module_id,
        input: Vec::new(),
        a: from,
        b: to,
        slice,
        slice_max: a.number("slice-max", slice.saturating_mul(16))?,
        fuel_max: a.number("fuel", 1_000_000_000_000)?,
        mem_max: MEM_MAX,
        nonce: u64::from_le_bytes(nonce),
    };
    if slice == 0 || reaction.slice_max < slice {
        return Err("--slice must be at least 1, and --slice-max at least --slice".into());
    }
    check_module(&runtime, &module, &reaction)?;

    let worker = Identity::generate()?;
    let mut params = a.params()?;
    (params.threshold, params.p_ppm, params.source_channels) = (0, PRIVATE_P_PPM, 1);

    let listener = TcpListener::bind(a.text("listen").unwrap_or("0.0.0.0:0")).map_err(|e| format!("--listen: {e}"))?;
    let port = listener.local_addr()?.port();
    let ip = match a.text("announce") {
        Some(ip) => ip.parse().map_err(|_| format!("--announce: \"{ip}\" is not an IP address"))?,
        None => source::local_ip(PORT),
    };
    // Reached on the address it listens on, which may exclude the loopback.
    let here = match listener.local_addr()?.ip() {
        ip if ip.is_unspecified() => std::net::Ipv4Addr::LOCALHOST.into(),
        ip => ip,
    };
    let here = std::net::SocketAddr::new(here, port);
    let grains = reaction.fission();
    let mut n = Node::new(
        id,
        Role::Source,
        reaction,
        bytes,
        runtime.clone(),
        module,
        Vec::new(),
        Scheduler::new(grains, params, Registry::default()),
        FANOUT,
        None,
        10_000,
        None,
        None,
    );
    n.human = Some(Human { local: worker.peer_id(), failure: Mutex::new(None) });
    let n = Arc::new(n);

    say(&format!("Computing {from}..{to} with {}.", plural(c, "core")));
    let target = Arc::new(Mutex::new(Some(n.clone())));
    std::thread::spawn(move || node::accept(target, listener));
    let s = n.clone();
    let votes = std::thread::spawn(move || node::compute(&s));
    let s = n.clone();
    std::thread::spawn(move || work(&s, &format!("ws://{here}"), &worker, &runtime, c));
    let s = n.clone();
    std::thread::spawn(move || progress(&s));
    node::announce(&n, &[format!("ws://{ip}:{port}")], PORT, None)?;
    source::close(&n, vec![votes])?;

    if let Some(f) = n.human.as_ref().and_then(|h| h.failure.lock().unwrap().take()) {
        return Err(f.into());
    }
    let archive = n.archiver().map_err(|e| format!("the partial results could not be joined: {e}"))?;
    let result = archive.ok_or("incomplete computation")?;
    let result = result.tree.result();
    let me = n.human.as_ref().map(|h| h.local);
    let others = n.state.lock().unwrap().scheduler.authors();
    let others = others.keys().filter(|v| matches!(v, Voter::Gluon(g) if Some(*g) != me)).count();
    let with = if others > 0 { format!(", with {}", plural(others, "other machine")) } else { String::new() };
    say(&format!("Done in {:.1} s{with}.", n.begin.elapsed().as_secs_f32()));
    match out {
        Some(f) => match std::fs::write(f, result) {
            Ok(()) => say(&format!("Result: {} ({} bytes).", f.display(), result.len())),
            // Never lose a long computation to a full disk.
            Err(e) => {
                println!("{}", hex(result));
                return Err(format!("cannot write {}: {e}; the result is above, in hexadecimal", f.display()).into());
            }
        },
        None => println!("{}", hex(result)),
    }
    Ok(())
}

/// Before launching: the first two grains, whole then fused. Finds at once a module that
/// fails, or one that slicing would silently make wrong (§ 3.1). Bounded by
/// [`CHECK_FUEL`]: nucleons too heavy for it are not checked.
fn check_module(runtime: &Runtime, module: &Module, r: &Reaction) -> Result<(), Error> {
    let grains = r.fission();
    let exec = |n: &Nucleon| -> Result<Option<Vec<u8>>, Error> {
        let x = runtime.execute(module, &Nucleon { fuel_max: n.fuel_max.min(CHECK_FUEL), ..n.clone() })?;
        match x.outcome {
            Outcome::Ok => Ok(Some(x.output)),
            Outcome::OutOfFuel if n.fuel_max > CHECK_FUEL => Ok(None),
            o => Err(failed(n.a, n.b, o).into()),
        }
    };
    let Some(left) = exec(&grains[0])? else { return Ok(()) };
    let Some(second) = grains.get(1) else { return Ok(()) };
    let Some(both) = r.nucleon(r.a, second.b) else { return Ok(()) };
    let Some(right) = exec(second)? else { return Ok(()) };
    // Assumes that each grain adds as much: true of digits, too high for a sum.
    let fused = runtime.fuse(module, &left, &right, CHECK_FUEL, r.mem_max)?;
    let more = fused.output.len().saturating_sub(left.len()) as u64;
    if (grains.len() as u64 - 1).saturating_mul(more) + left.len() as u64 > OUTPUT_MAX as u64 {
        say(&format!(
            "Warning: the result seems larger than {} KB, the most a module can return: this will probably fail.",
            OUTPUT_MAX / 1024
        ));
    }
    let Some(whole) = exec(&both)? else { return Ok(()) };
    if fused.outcome == Outcome::OutOfFuel {
        return Ok(());
    }
    if fused.outcome != Outcome::Ok || fused.output != whole {
        return Err(format!(
            "this module gives another result when its range is cut every {} units: try another --slice \
             (a multiple of what the module needs), or the same value for --slice and --slice-max",
            r.slice
        )
        .into());
    }
    Ok(())
}

/// Why a nucleon without a result stops a `run`.
pub fn failed(a: u64, b: u64, o: Outcome) -> String {
    match o {
        Outcome::OutOfFuel => format!("the slice {a}..{b} ran out of instructions: raise --fuel, or lower --slice"),
        _ => format!("the module fails on {a}..{b}: is it a Nuclear module, and does it accept this range?"),
    }
}

/// The gluon of this machine.
fn work(n: &Node, addr: &str, id: &Identity, runtime: &Arc<Runtime>, c: usize) {
    let channels = Channels::start(runtime.clone(), c);
    let r = ReactionInfo { id: n.reaction_id, module_id: n.reaction.module_id, need: 0, room: 0 };
    let me = n.id.peer_id();
    let end = gluon::serve(addr, &r, me, me, None, Vec::new(), id, None, runtime, &channels, c, Cheat::NONE, false);
    match end {
        Ok(Issue::End(..)) => {}
        Err(e) => n.fail(format!("this machine cannot reach itself at {addr}: {e}")),
        Ok(_) => n.fail(
            "this machine contradicted itself on the same slice: \
             either the module is not deterministic or the hardware is failing"
                .into(),
        ),
    }
}

/// On a terminal, one line rewritten twice a second; otherwise one line every 10%.
fn progress(n: &Node) {
    let live = std::io::stderr().is_terminal();
    let mut shown = 0;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let e = n.state.lock().unwrap();
        if e.finished() || e.abort {
            return;
        }
        let percent = 100 * e.scheduler.accepted() / e.scheduler.nucleons().max(1);
        let line = format!("{percent}%, {}, {} s", plural(e.children, "machine"), n.begin.elapsed().as_secs());
        drop(e);
        if live {
            eprint!("\r{line:<60}");
        } else if percent >= shown + 10 {
            shown = percent;
            eprintln!("{line}");
        }
    }
}

/// The source, its reaction and its addresses, from a link.
fn read_link(link: &str) -> Result<(PeerId, ReactionInfo, Vec<String>), Error> {
    let p = nuclear_core::from_link(link)
        .filter(check)
        .ok_or("this link is incomplete or altered: copy it whole, from \"nuclear:\" to the end of the line")?;
    if p.body.abi != ABI || p.body.role != Role::Source {
        return Err("this link is not one of a source of this version of Nuclear".into());
    }
    if p.body.mode == Mode::Private {
        return Err("this computation is private: join it with nuclear gluon --follow, --key and --cert".into());
    }
    let r = p.body.reactions.first().ok_or("this link announces no computation")?.clone();
    Ok((p.body.emitter, r, p.body.addrs))
}

pub fn join(raw: &[String]) -> Result<(), Error> {
    let (words, a) = parse(raw, &["channels"])?;
    let [link] = &words[..] else {
        return Err("usage: nuclear join <link>, with the link printed by nuclear run".into());
    };
    let (from, r, addrs) = read_link(link)?;
    let c = cores(&a)?;
    let id = Identity::generate()?;
    let runtime = Arc::new(Runtime::new()?);
    let channels = Channels::start(runtime.clone(), c);
    say(&format!("Joining {} with {}. Ctrl-C to leave.", addrs.join(" or "), plural(c, "core")));
    let begin = Instant::now();
    let mut pions = Vec::new();
    let mut welcomed = false;
    let mut waits = RETRIES.iter();
    loop {
        let mut errors = Vec::new();
        for addr in &addrs {
            let p = pions.clone();
            match gluon::serve(addr, &r, from, from, None, p, &id, None, &runtime, &channels, c, Cheat::NONE, false) {
                Ok(Issue::End(n, _)) => {
                    let (n, s) = (plural(n as usize, "result"), begin.elapsed().as_secs());
                    say(&format!("Finished: this machine returned {n} in {s} s."));
                    return Ok(());
                }
                Ok(Issue::Orphan { pions: kept, .. }) => {
                    // Known to work: a cut is worth waiting for, with what is already computed.
                    (pions, welcomed, waits) = (kept, true, RETRIES.iter());
                    errors.push(format!("{addr}: connection lost"));
                    break;
                }
                Ok(_) => return Err("the source refused this machine".into()),
                Err(e) => errors.push(format!("{addr}: {e}")),
            }
        }
        let errors = errors.join("; ");
        match waits.next().filter(|_| welcomed) {
            Some(&s) => {
                say(&format!("{errors}. Trying again in {s} s."));
                std::thread::sleep(Duration::from_secs(s));
            }
            None if welcomed => return Err(format!("the source is gone, finished or stopped ({errors})").into()),
            None => {
                return Err(format!(
                    "cannot reach the source ({errors}). Is it still computing, on the same network, \
                     with no firewall in between?"
                )
                .into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(range("0..2000").unwrap(), (0, 2000));
        for s in ["2000", "0-2000", "0..", "..5", "5..5", "9..3", "-1..4", "0..=4"] {
            assert!(range(s).is_err(), "{s}");
        }
    }

    #[test]
    fn slices_are_even_powers_of_two() {
        assert_eq!(default_slice(0, 1), 2);
        assert_eq!(default_slice(0, 2_000), 2);
        assert_eq!(default_slice(0, 10_000), 16);
        assert_eq!(default_slice(1_000, 1_000 + (1 << 20)), 1 << 10);
        assert_eq!(default_slice(0, u64::MAX), 1 << 54);
    }

    #[test]
    fn options_anywhere_none_unknown() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let (w, a) = parse(&s(&["--out", "f", "m.wasm", "--slice", "4", "0..8"]), &["out", "slice"]).unwrap();
        assert_eq!((w, a.text("out"), a.text("slice")), (s(&["m.wasm", "0..8"]), Some("f"), Some("4")));
        assert!(parse(&s(&["--ouput", "f"]), &["out"]).is_err());
        assert!(parse(&s(&["--out"]), &["out"]).is_err());
        assert!(parse(&s(&["--out", "--slice", "4"]), &["out", "slice"]).is_err());
    }
}
