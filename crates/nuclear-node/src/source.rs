//! Source role: launches a reaction, coordinates it (§ 4.1: its direct gluons, and
//! up to `--coordinators` delegations, each one the range of a coordinator),
//! verifies it (design § 5.1: entanglement of the newcomers, measurement of the
//! trusted, arbitration, banning), fuses and prints the result. Serving the
//! children is shared with the coordinator: `node.rs`.
//!
//! With `--reputation <file>`, the reputation and the banned (§ 5.2) are read back
//! at the start and rewritten at the end; it holds for the whole cascade (the
//! coordinators ask for it for each of their children).
//!
//! With `--relay`, the source keeps a control connection to the relay: it
//! publishes its photons there and receives there the circuits of the gluons that
//! cannot reach it directly (design § 6.4). Its photon then announces the address
//! `relay+ws://…` (and `relay+wss://…` with `--relay-wss`, for browsers).

use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nuclear_core::scheduler::{Registry, Scheduler, Voter};
use nuclear_core::{Reaction, Role, hash, hex};
use nuclear_exec::Runtime;
use nuclear_net::photon::{GROUP_V4, PORT};

use crate::control::RelayLink;
use crate::node::{self, Cascade, FANOUT, Node};
use crate::{Args, Error};

/// Default minimum reputation of a coordinator (`R_coord`, v0.13).
pub const R_COORD: u32 = 10_000;

pub fn launch(a: &Args) -> Result<(), Error> {
    let bytes = std::fs::read(a.required("module")?)?;
    let id = Arc::new(a.identity()?);
    let member = a.member(&id)?;
    let module_id = hash(&bytes);
    let reaction = Reaction {
        source: id.peer_id(),
        module_id,
        input: Vec::new(),
        a: a.number("a", 0)?,
        b: a.number("b", 0)?,
        slice: a.number("slice", 0)?,
        slice_max: 0,
        fuel_max: a.number("fuel", 1_000_000_000_000)?,
        mem_max: a.number("mem", 64)?,
        nonce: a.number("nonce", 0)?,
    };
    if reaction.slice == 0 || reaction.a >= reaction.b {
        return Err("--a < --b and --slice > 0 are required".into());
    }
    // Adaptive slices (§ 4.4): up to 16 grains by default; the module must accept a range
    // of `slice_max` units.
    let reaction = Reaction { slice_max: a.number("slice-max", reaction.slice.saturating_mul(16))?, ..reaction };
    if reaction.slice_max < reaction.slice {
        return Err("--slice-max >= --slice is required".into());
    }
    let params = a.params()?;
    let reputation_file = a.text("reputation").filter(|v| !v.is_empty()).map(str::to_owned);
    let registry = match &reputation_file {
        Some(f) => match std::fs::read(f) {
            Ok(o) => nuclear_core::decode::<Registry>(&o).map_err(|e| format!("{f}: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Registry::default(),
            Err(e) => return Err(format!("{f}: {e}").into()),
        },
        None => Registry::default(),
    };
    let source_channels = params.source_channels;
    let lease_ms = a.number("delegation-lease-ms", 10_000)?;
    let cascade = match a.number::<usize>("coordinators", 0)? {
        0 => None,
        c => Some(Cascade { coordinators: c, threshold: a.coord_threshold()? }),
    };
    let runtime = Arc::new(Runtime::new()?);
    let module = runtime.load(&module_id, &bytes)?;
    let nucleons = reaction.fission();
    let n = nucleons.len();
    let listener = TcpListener::bind(a.text("listen").filter(|v| !v.is_empty()).unwrap_or("0.0.0.0:0"))?;
    let photon_port = a.number("photon-port", PORT)?;
    let ip = match a.text("announce").filter(|v| !v.is_empty()) {
        Some(ip) => ip.parse::<IpAddr>()?,
        None => local_ip(photon_port),
    };
    let direct = format!("ws://{ip}:{}", listener.local_addr()?.port());
    let src = Arc::new(Node::new(
        id.clone(),
        Role::Source,
        reaction.clone(),
        bytes,
        runtime,
        module,
        Vec::new(),
        Scheduler::new(nucleons, params, registry),
        a.number("fanout", FANOUT)?.max(1),
        cascade,
        lease_ms,
        None,
        member,
    ));
    node::guard(&src);
    println!("SOURCE {}", id.peer_id().hex());
    let target = Arc::new(Mutex::new(Some(src.clone())));
    let mut addrs = Vec::new();
    if !a.flag("no-direct") {
        addrs.push(direct);
    }
    let relay = match a.relay()? {
        Some((url, ping)) => {
            let r = RelayLink::launch(&url, ping, id.clone(), None)?;
            *r.target.lock().unwrap() = Some(src.clone());
            addrs.push(r.address());
            if let Some(wss) = a.text("relay-wss").filter(|v| !v.is_empty()) {
                addrs.push(nuclear_core::relay_address(wss, &r.relay));
            }
            Some(r)
        }
        None => None,
    };
    if addrs.is_empty() {
        return Err("no address to announce (--no-direct without --relay)".into());
    }
    println!("REACTION {} nucleons={n} address={}", hex(&src.reaction_id), addrs.join(","));

    let c = target.clone();
    std::thread::spawn(move || node::accept(c, listener));
    let calculations: Vec<_> = (0..source_channels)
        .map(|_| {
            let s = src.clone();
            std::thread::spawn(move || node::compute(&s))
        })
        .collect();
    node::announce(&src, &addrs, photon_port, relay.as_deref())?;
    close(&src, calculations)?;
    conclude(&src)?;
    if let Some(f) = reputation_file {
        // Atomic write: a half-written file would make everything forgotten.
        let tmp = format!("{f}.tmp");
        std::fs::write(&tmp, nuclear_core::encode(src.state.lock().unwrap().scheduler.registry()))?;
        std::fs::rename(&tmp, &f)?;
    }
    Ok(())
}

/// Reaction finished: the children receive End, the branches fold back (no more audits);
/// leaves them time to send it.
pub fn close(src: &Node, calculations: Vec<JoinHandle<Result<(), String>>>) -> Result<(), Error> {
    for c in calculations {
        c.join().map_err(|_| "source computation: panic")??;
    }
    {
        let mut e = src.state.lock().unwrap();
        e.clos = true;
        e.folded = true;
    }
    src.cv.notify_all();
    let limit = Instant::now() + Duration::from_secs(2);
    while src.connections.load(Ordering::SeqCst) > 0 && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Fuses the results in the order of the range and prints the END line.
fn conclude(src: &Node) -> Result<(), Error> {
    let archive = src.archiver()?.ok_or("incomplete reaction")?;
    let (output, root) = (archive.tree.result(), archive.tree.root());
    let e = src.state.lock().unwrap();
    let authors = e.scheduler.authors();
    let gluons: Vec<String> = authors
        .iter()
        .filter_map(|(v, n)| match v {
            Voter::Gluon(g) => Some(format!("{}:{n}", &g.hex()[..16])),
            Voter::Source => None,
        })
        .collect();
    let st = e.scheduler.stats();
    let nucleons = e.scheduler.accepted();
    // nucleons: accepted (delegated ones included); fresh, copies, measurements,
    // arbitrations: executions by kind, cascade included; source: those of the nodes
    // themselves; direct: nucleons accepted here without delegation; root: Merkle root
    // (§ 5.6).
    println!(
        "END nucleons={nucleons} direct={} fresh={} copies={} measurements={} arbitrations={} audits={} source={} decoherences={} \
         banned={} adopted={} expired={} overhead_ppm={} gluons={} root={} hash={} result={}",
        authors.values().sum::<u64>(),
        st.fresh,
        st.copies,
        st.measurements,
        st.arbitrations,
        st.audits,
        st.source,
        st.decoherences,
        st.banned,
        st.adopted,
        st.expired,
        st.overhead_ppm(nucleons),
        gluons.join(","),
        hex(&root),
        hex(&hash(output)),
        hex(output)
    );
    Ok(())
}

/// Address of the interface that carries the multicast (no packet is sent).
pub fn local_ip(port: u16) -> IpAddr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| s.connect((GROUP_V4, port)).and_then(|_| s.local_addr()))
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_unspecified())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}
