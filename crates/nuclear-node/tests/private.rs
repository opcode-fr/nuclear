//! Private mode end to end (design § 5.5), in separate processes: the network is
//! created and managed with the commands; strangers, expired and revoked machines
//! are refused; a machine revoked or expired during a reaction is cut, in the star
//! and in the cascade, and the result stays right.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nuclear_core::msg::Msg;
use nuclear_core::{ABI, CertBody, Credentials, PeerId, encode, unhex};
use nuclear_net::member::unix_now;
use nuclear_net::{Identity, Session};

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

/// A running node: its process and its lines (both outputs), all kept in `seen`.
struct Node {
    proc: Proc,
    rx: mpsc::Receiver<String>,
    seen: Vec<String>,
}

fn launch(args: &[&str]) -> Node {
    let mut c = Command::new(NUCLEAR).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (tx, rx) = mpsc::channel();
    let (o, e) = (c.stdout.take().unwrap(), c.stderr.take().unwrap());
    let tx2 = tx.clone();
    std::thread::spawn(move || BufReader::new(o).lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
    std::thread::spawn(move || BufReader::new(e).lines().map_while(Result::ok).try_for_each(|l| tx2.send(l)));
    Node { proc: Proc(c), rx, seen: Vec::new() }
}

impl Node {
    /// The next line that contains `what`.
    fn wait(&mut self, what: &str) -> String {
        let limit = Instant::now() + Duration::from_secs(240);
        loop {
            let rest = limit.saturating_duration_since(Instant::now());
            let l = self.rx.recv_timeout(rest).unwrap_or_else(|_| panic!("no line {what}; read: {:#?}", self.seen));
            self.seen.push(l.clone());
            if l.contains(what) {
                return l;
            }
        }
    }

    /// The `END` of a source: right digits and 120 nucleons.
    fn end(&mut self) -> String {
        let end = self.wait("END nucleons=");
        assert!(self.proc.0.wait().unwrap().success());
        assert!(field(&end, "result").starts_with(PI_HEX), "{end}");
        assert_eq!(field(&end, "nucleons"), "120", "{end}");
        end
    }
}

fn field<'a>(l: &'a str, k: &str) -> &'a str {
    l.split(' ').find_map(|x| x.strip_prefix(k).and_then(|x| x.strip_prefix('='))).unwrap()
}

/// The administrator's directory and the machines' files, in a temporary directory.
struct Net(PathBuf);

impl Drop for Net {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn command(args: &[&str]) -> Result<String, String> {
    let o = Command::new(NUCLEAR).args(args).output().unwrap();
    match o.status.success() {
        true => Ok(String::from_utf8(o.stdout).unwrap()),
        false => Err(String::from_utf8(o.stderr).unwrap()),
    }
}

impl Net {
    fn create(k: &str) -> Self {
        let d = std::env::temp_dir().join(format!("nuclear-private-{}-{k}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let n = Net(d);
        command(&["network", "create", "--dir", &n.path("admin")]).unwrap();
        n
    }

    fn path(&self, f: &str) -> String {
        self.0.join(f).to_str().unwrap().to_string()
    }

    /// A new key for the machine `name`, not admitted yet.
    fn machine(&self, name: &str) -> String {
        let o = command(&["id", "--key", &self.path(&format!("{name}.key"))]).unwrap();
        o.trim().strip_prefix("PEER ").unwrap().to_string()
    }

    fn admit(&self, name: &str) -> String {
        let id = self.machine(name);
        let (dir, cert) = (self.path("admin"), self.path(&format!("{name}.cert")));
        command(&["network", "admit", "--dir", &dir, "--node", &id, "--name", name, "--out", &cert]).unwrap();
        id
    }

    /// A certificate that expires in `s` seconds (the command counts in days).
    fn admit_for(&self, name: &str, s: u64) -> String {
        let id = self.machine(name);
        std::fs::write(self.path(&format!("{name}.cert")), encode(&self.cert(&id, unix_now() + s))).unwrap();
        id
    }

    fn cert(&self, node: &str, until: u64) -> nuclear_core::Cert {
        let key = Identity::from_file(self.path("admin/network.key").as_ref()).unwrap();
        let node = PeerId::from_hex(node).unwrap();
        key.sign(CertBody { network: key.peer_id(), node, name: "test".into(), until })
    }

    /// Revokes, then drops the list on `to` only.
    fn revoke(&self, who: &str, to: &str) {
        command(&["network", "revoke", "--dir", &self.path("admin"), "--node", who]).unwrap();
        let (list, tmp) = (self.path(&format!("{to}.cert.revocations")), self.path("list.tmp"));
        std::fs::copy(self.path("admin/revocations"), &tmp).unwrap();
        std::fs::rename(tmp, list).unwrap();
    }

    fn launch(&self, role: &str, name: &str, port: &str, more: &[&str]) -> Node {
        let (key, cert) = (self.path(&format!("{name}.key")), self.path(&format!("{name}.cert")));
        let mut args = vec![role, "--key", &key, "--cert", &cert, "--photon-port", port];
        args.extend(more);
        launch(&args)
    }

    /// 120 nucleons; `long`: 9,600 digits instead of 1,200, some 60 times the computation, to
    /// have time to revoke before the end.
    fn source(&self, port: &str, long: bool, more: &[&str]) -> Node {
        let (b, slice) = if long { ("9600", "80") } else { ("1200", "10") };
        let mut args = vec!["--module", MODULE, "--a", "0", "--b", b, "--slice", slice, "--slice-max", slice];
        args.extend(["--announce", "127.0.0.1", "--p-ppm", "0"]);
        args.extend(more);
        self.launch("source", "source", port, &args)
    }
}

/// Port specific to each test: no photons crossed with another node of the machine.
fn port(k: u32) -> String {
    (20_000 + 4 * (std::process::id() % 2_500) + k).to_string()
}

/// Time for a gluon to return a few pions.
fn let_it_compute() {
    std::thread::sleep(Duration::from_secs(2));
}

fn address(source: &mut Node) -> (String, [u8; 32]) {
    let l = source.wait("REACTION ");
    (field(&l, "address").to_string(), unhex(l.split(' ').nth(1).unwrap()).unwrap().try_into().unwrap())
}

#[test]
fn strangers_expired_and_revoked_are_refused() {
    let net = Net::create("refusals");
    let sid = net.admit("source");
    let good = net.admit("good");
    let stolen = net.admit("stolen");
    net.revoke("stolen", "source");
    let port = port(0);
    let mut source = net.source(&port, false, &[]);
    source.wait("PRIVATE ");
    let (url, reaction_id) = address(&mut source);
    let id = |name: &str| Identity::from_file(net.path(&format!("{name}.key")).as_ref()).unwrap();
    let hello = Msg::Hello { abi: ABI, reaction_id, channels: 1 };
    let show = |cert| Msg::Credentials(Box::new(Credentials { cert, revocations: None }));
    let refusal = |id: &Identity, m: &Msg| {
        let mut s = Session::connect(&url, id).unwrap();
        s.send(m).unwrap();
        match s.receive::<Msg>().unwrap() {
            Msg::Refusal { reason } => reason,
            m => panic!("not refused: {m:?}"),
        }
    };
    let now = unix_now();
    net.machine("unknown");
    let unknown = id("unknown");
    assert!(refusal(&unknown, &hello).contains("certificate required"));
    // The certificate of another, seen in a photon.
    assert!(refusal(&unknown, &show(net.cert(&good, now + 60))).contains("not a member"));
    let other = Identity::generate().unwrap();
    let body = CertBody { network: other.peer_id(), node: unknown.peer_id(), name: "x".into(), until: now + 60 };
    assert!(refusal(&unknown, &show(other.sign(body))).contains("not a member"));
    assert!(refusal(&id("good"), &show(net.cert(&good, now - 1))).contains("expired"));
    assert!(refusal(&id("stolen"), &show(net.cert(&stolen, now + 60))).contains("revoked"));

    // A public gluon does not even answer the photon; a member computes everything.
    let mut public = launch(&["gluon", "--follow", &sid, "--channels", "1", "--photon-port", &port]);
    let _member = net.launch("gluon", "good", &port, &["--follow", &sid, "--channels", "2"]);
    let end = source.end();
    assert_eq!(field(&end, "gluons"), format!("{}:120", &good[..16]), "{end}");
    // No trial period, no measurement: not one computation too many.
    assert_eq!(field(&end, "overhead_ppm"), "0", "{end}");
    public.wait("GLUON ");
    assert!(public.rx.try_recv().is_err(), "the public gluon did nothing");
}

#[test]
fn revoked_then_expired_during_a_star() {
    let net = Net::create("star");
    let sid = net.admit("source");
    let (stolen, good) = (net.admit("stolen"), net.admit("good"));
    let port = port(1);
    let mut source = net.source(&port, true, &[]);
    let follow = ["--follow", sid.as_str(), "--channels", "1"];
    source.wait("REACTION ");
    let _stolen = net.launch("gluon", "stolen", &port, &follow);
    source.wait(&format!("GLUON {stolen}"));
    let_it_compute();
    net.revoke("stolen", "source");
    source.wait(&format!("REVOKED {stolen}"));
    let banned = source.wait(&format!("BANNED {stolen}"));
    assert_ne!(field(&banned, "returned"), "0", "its results go back in play");

    // A certificate that runs out: cut, but what it returned as a member stays.
    let short = net.admit_for("short", 4);
    let _short = net.launch("gluon", "short", &port, &follow);
    source.wait(&format!("GLUON {short}"));
    source.wait(&format!("EXPIRED {short}"));

    let _good = net.launch("gluon", "good", &port, &follow);
    let end = source.end();
    let gluons = field(&end, "gluons");
    assert!(!gluons.contains(&stolen[..16]), "{end}");
    assert!(gluons.contains(&short[..16]) && gluons.contains(&good[..16]), "{end}");
}

#[test]
fn revocations_go_down_the_cascade() {
    let net = Net::create("cascade");
    let sid = net.admit("source");
    let (coord, stolen) = (net.admit("coord"), net.admit("stolen"));
    net.admit("good");
    let port = port(2);
    // One direct child: the coordinator takes the place, the gluons go to it.
    let cascade = ["--coordinators", "1", "--fanout", "1", "--delegation-lease-ms", "3000"];
    let mut source = net.source(&port, true, &cascade);
    source.wait("REACTION ");
    let more = ["--follow", sid.as_str(), "--p-ppm", "0", "--announce", "127.0.0.1"];
    let mut c = net.launch("coordinator", "coord", &port, &more);
    // No reputation yet: in private mode, the certificate is enough to coordinate.
    c.wait("MANDATE ");
    let follow = ["--follow", sid.as_str(), "--channels", "1"];
    let _stolen = net.launch("gluon", "stolen", &port, &follow);
    c.wait(&format!("GLUON {stolen}"));
    let_it_compute();
    // Dropped on the source only: the coordinator learns it from its parent.
    net.revoke("stolen", "source");
    c.wait(&format!("REVOKED {stolen}"));
    c.wait(&format!("BANNED {stolen}"));

    let mut good = net.launch("gluon", "good", &port, &follow);
    c.wait("GLUON ");
    let_it_compute();
    net.revoke("coord", "source");
    source.wait(&format!("REVOKED {coord}"));
    source.wait(&format!("TAKEN-BACK {coord}"));
    good.wait("ORPHAN ");
    let end = source.end();
    assert!(!field(&end, "gluons").contains(&stolen[..16]), "{end}");
}

/// Through a relay (§ 6.4), which is not a member: the admission is end to end.
#[cfg(feature = "relay")]
#[test]
fn members_through_a_relay() {
    let net = Net::create("relay");
    let sid = net.admit("source");
    let good = net.admit("good");
    let mut relay = launch(&["relay", "--listen", "127.0.0.1:0"]);
    let url = format!("ws://{}", field(&relay.wait("RELAY "), "listen"));
    // Distinct photon ports: no multicast can connect them.
    let mut source = net.source(&port(3), false, &["--relay", &url, "--no-direct"]);
    source.wait("REACTION ");
    let follow = ["--follow", sid.as_str(), "--relay", &url, "--channels", "1"];
    let _good = net.launch("gluon", "good", &port(0), &follow);
    let end = source.end();
    assert_eq!(field(&end, "gluons"), format!("{}:120", &good[..16]), "{end}");
}

#[test]
fn management_commands() {
    let net = Net::create("commands");
    let dir = net.path("admin");
    assert!(command(&["network", "create", "--dir", &dir]).unwrap_err().contains("already exists"));
    assert!(command(&["network", "list", "--dir", &net.path("nowhere")]).is_err());
    let a = net.admit("a");
    let b = net.machine("b");
    let admit = |node: &str, name: &str| {
        command(&["network", "admit", "--dir", &dir, "--node", node, "--name", name, "--out", &net.path("x.cert")])
    };
    assert!(admit(&b, "a").unwrap_err().contains("already another machine"));
    admit(&a, "a").expect("renewal");
    let revoke = |who: &str| command(&["network", "revoke", "--dir", &dir, "--node", who]);
    assert!(revoke("nobody").is_err());
    revoke("a").unwrap();
    assert!(admit(&a, "a").unwrap_err().contains("revoked"), "a revoked key never comes back");
    admit(&b, "a").expect("the name is free again, for a new key");
    let l = command(&["network", "list", "--dir", &dir]).unwrap();
    assert!(l.contains(&format!("MEMBER {a} revoked name=a")), "{l}");
    assert!(l.contains(&format!("MEMBER {b} days=90 name=a")), "{l}");
    assert_eq!(l.lines().count(), 3, "{l}");
    // Never the public mode by mistake.
    let source = |more: &[&str]| {
        let mut v = vec!["source", "--module", MODULE, "--b", "10", "--slice", "10"];
        v.extend(more);
        command(&v).unwrap_err()
    };
    let (key, cert) = (net.path("b.key"), net.path("x.cert"));
    assert!(source(&["--cert", &cert]).contains("requires --key"));
    assert!(source(&["--key", &key, "--cert"]).contains("--cert missing"));
    assert!(source(&["--key", &key, "--revocations", "x"]).contains("without --cert"));
    assert!(source(&["--key", &net.path("a.key"), "--cert", &cert]).contains("our certificate"));
}
