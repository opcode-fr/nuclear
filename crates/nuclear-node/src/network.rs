//! Management of a private network (design § 5.5), on the administrator's machine:
//! the directory `--dir` holds the network key, which never goes onto a compute
//! machine, the signed revocation list and the register of the admitted nodes.
//!
//! ```text
//! nuclear id --key <file>                                  on each machine: its PeerId
//! nuclear network create --dir D
//! nuclear network admit  --dir D --node <PeerId> --name N --out <cert> [--days 90]
//! nuclear network revoke --dir D --node <PeerId|name>
//! nuclear network list   --dir D
//! ```
//!
//! `revoke` rewrites `D/revocations`: drop it on the source, it goes down the
//! cascade by itself. A revoked key never comes back: the machine takes a new one.

use std::path::{Path, PathBuf};

use nuclear_core::{CertBody, NAME_MAX, PeerId, REVOKED_MAX, Revocations, RevocationsBody, decode, encode};
use nuclear_net::member::{unix_now, write_atomic};
use nuclear_net::{Identity, check};

use crate::{Args, Error};

const DAY: u64 = 86_400;
/// Default validity of a certificate (Decision).
const DAYS: u64 = 90;

/// A node of the register: one line `PeerId until name` per certificate issued.
struct Entry {
    node: PeerId,
    until: u64,
    name: String,
}

struct Admin {
    dir: PathBuf,
    key: Identity,
    list: Revocations,
    register: Vec<Entry>,
}

pub fn launch(raw: &[String]) -> Result<(), Error> {
    let a = Args::read(raw.get(1..).unwrap_or_default())?;
    let dir = Path::new(a.required("dir")?);
    match raw.first().map(String::as_str) {
        Some("create") => create(dir),
        Some("admit") => Admin::open(dir)?.admit(&a),
        Some("revoke") => Admin::open(dir)?.revoke(a.required("node")?),
        Some("list") => Admin::open(dir)?.print(),
        _ => Err("usage: nuclear network create|admit|revoke|list --dir <dir> (see the header of network.rs)".into()),
    }
}

/// `nuclear id`: the PeerId of a machine, whose key is created if need be.
pub fn identity(a: &Args) -> Result<(), Error> {
    println!("PEER {}", Identity::from_file(a.required("key")?.as_ref())?.peer_id().hex());
    Ok(())
}

fn create(dir: &Path) -> Result<(), Error> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)?;
    let file = dir.join("network.key");
    if file.exists() {
        return Err(format!("{}: this network already exists", file.display()).into());
    }
    let key = Identity::from_file(&file)?;
    write_list(dir, &key, 0, Vec::new())?;
    println!("NETWORK {}", key.peer_id().hex());
    Ok(())
}

fn write_list(dir: &Path, key: &Identity, last: u64, revoked: Vec<(PeerId, u64)>) -> Result<(), Error> {
    // The time as a number: still increasing after a restored backup.
    let seq = unix_now().max(last + 1);
    let l = key.sign(RevocationsBody { network: key.peer_id(), seq, revoked });
    write_atomic(&dir.join("revocations"), &encode(&l))?;
    Ok(())
}

impl Admin {
    fn open(dir: &Path) -> Result<Self, Error> {
        let file = dir.join("network.key");
        if !file.exists() {
            return Err(format!("{}: no such network (nuclear network create)", file.display()).into());
        }
        let key = Identity::from_file(&file)?;
        let list: Revocations = decode(&std::fs::read(dir.join("revocations"))?)?;
        if list.body.network != key.peer_id() || !check(&list) {
            return Err("revocations: not signed by this network".into());
        }
        let register = match std::fs::read_to_string(dir.join("members")) {
            Ok(t) => t.lines().map(|l| parse(l).ok_or_else(|| format!("members: invalid line: {l}"))).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        }?;
        Ok(Admin { dir: dir.into(), key, list, register })
    }

    fn is_revoked(&self, node: &PeerId) -> bool {
        self.list.body.revoked.iter().any(|(g, _)| g == node)
    }

    fn admit(self, a: &Args) -> Result<(), Error> {
        let node = PeerId::from_hex(a.required("node")?).ok_or("--node: hexadecimal PeerId expected")?;
        let name = a.required("name")?;
        if name.len() > NAME_MAX || name.chars().any(char::is_control) || PeerId::from_hex(name).is_some() {
            return Err(format!("--name: {NAME_MAX} bytes at most, without control characters, not a PeerId").into());
        }
        if self.register.iter().any(|m| m.name == name && m.node != node && !self.is_revoked(&m.node)) {
            return Err(format!("--name: \"{name}\" is already another machine").into());
        }
        if self.is_revoked(&node) {
            return Err("this key was revoked: the machine needs a new one".into());
        }
        let days = a.number("days", DAYS)?;
        if !(1..=3650).contains(&days) {
            return Err("--days: 1 to 3650".into());
        }
        let until = unix_now() + days * DAY;
        // The register first: a certificate issued is never unknown to it.
        let line = format!("{} {until} {name}\n", node.hex());
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("members"))?;
        std::io::Write::write_all(&mut f, line.as_bytes())?;
        let cert = self.key.sign(CertBody { network: self.key.peer_id(), node, name: name.into(), until });
        write_atomic(a.required("out")?.as_ref(), &encode(&cert))?;
        println!("ADMITTED {} name={name} days={days}", node.hex());
        Ok(())
    }

    fn revoke(self, who: &str) -> Result<(), Error> {
        let node = match PeerId::from_hex(who) {
            Some(g) => g,
            // A name taken again after a revocation: the machine that is still admitted.
            None => self
                .register
                .iter()
                .find(|m| m.name == who && !self.is_revoked(&m.node))
                .map(|m| m.node)
                .ok_or_else(|| format!("--node: \"{who}\" is not an admitted machine"))?,
        };
        if self.is_revoked(&node) {
            return Err("already revoked".into());
        }
        let now = unix_now();
        // Unknown to the register (lost?): kept in the list for ever.
        let until = self.register.iter().filter(|m| m.node == node).map(|m| m.until).max().unwrap_or(u64::MAX);
        // An expired certificate is refused anyway: its entry goes, the list stays short.
        let mut revoked: Vec<_> = self.list.body.revoked.iter().copied().filter(|(_, u)| *u > now).collect();
        revoked.push((node, until));
        if revoked.len() > REVOKED_MAX {
            return Err(format!("more than {REVOKED_MAX} machines revoked: create a new network").into());
        }
        let k = revoked.len();
        write_list(&self.dir, &self.key, self.list.body.seq, revoked)?;
        println!("REVOKED {} list={} nodes={k}", node.hex(), self.dir.join("revocations").display());
        Ok(())
    }

    fn print(self) -> Result<(), Error> {
        let now = unix_now();
        println!("NETWORK {} revocations={}", self.key.peer_id().hex(), self.list.body.seq);
        for (i, m) in self.register.iter().enumerate() {
            // Renewed: only its last certificate.
            if self.register[i + 1..].iter().any(|x| x.node == m.node) {
                continue;
            }
            let state = if self.is_revoked(&m.node) {
                "revoked".into()
            } else if m.until <= now {
                "expired".into()
            } else {
                format!("days={}", (m.until - now).div_ceil(DAY))
            };
            println!("MEMBER {} {state} name={}", m.node.hex(), m.name);
        }
        Ok(())
    }
}

fn parse(l: &str) -> Option<Entry> {
    let mut it = l.splitn(3, ' ');
    Some(Entry { node: PeerId::from_hex(it.next()?)?, until: it.next()?.parse().ok()?, name: it.next()?.into() })
}
