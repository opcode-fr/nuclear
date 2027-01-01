//! Tool of the demonstrator's source: the key signs offline, then is no longer
//! needed (design § 4.8). The seed comes through `NUCLEAR_SOURCE` (64 hexadecimal
//! digits), never as an argument; it is never printed.
//!
//!     source key <file>                            new seed (mode 0600)
//!     source public                                public key
//!     source work-order <module.wasm> <input hex> <a> <b> <grain> <fuel/unit> <output>
//!     source invite <name> <days>                  fragment of the invitation link
//!     source learn-order <module> <text> <variants> <slice> <batch> <sigma> <step> <seed> <generations> <output>
//!                                                  work order of a training (design § 4.9)

use nuclear_core::learn::Settings;
use nuclear_core::logbook::{InvitationBody, WorkOrderBody};
use nuclear_core::{ABI, Reaction, encode, hash, hex};
use nuclear_net::Identity;

fn bytes(h: &str) -> Vec<u8> {
    assert!(h.is_ascii() && h.len().is_multiple_of(2), "hexadecimal expected");
    (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).expect("hexadecimal")).collect()
}

fn source() -> Identity {
    let g = std::env::var("NUCLEAR_SOURCE").expect("NUCLEAR_SOURCE missing");
    Identity::from_seed(bytes(g.trim()).try_into().expect("32 bytes"))
}

fn seed() -> [u8; 32] {
    let mut g = [0; 32];
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom").unwrap(), &mut g).unwrap();
    g
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<u64>().expect("integer");
    match a.first().map(String::as_str) {
        Some("key") => {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&a[1]).unwrap();
            std::io::Write::write_all(&mut f, hex(&seed()).as_bytes()).unwrap();
        }
        Some("public") => println!("{}", source().peer_id().hex()),
        Some("work-order") => {
            let id = source();
            let reaction = Reaction {
                source: id.peer_id(),
                module_id: hash(&std::fs::read(&a[1]).unwrap()),
                input: bytes(&a[2]),
                a: n(3),
                b: n(4),
                slice: n(5),
                slice_max: n(5),
                fuel_max: n(5) * n(6),
                mem_max: 64,
                nonce: 0,
            };
            println!("reaction={} grains={}", hex(&reaction.id()), (n(4) - n(3)).div_ceil(n(5)));
            std::fs::write(&a[7], encode(&id.sign(WorkOrderBody { abi: ABI, reaction }))).unwrap();
        }
        Some("learn-order") => {
            let id = source();
            let text = std::fs::read(&a[2]).unwrap();
            let settings = Settings {
                batch: n(5) as u32,
                sigma: n(6) as i32,
                step: n(7) as u32,
                seed: n(8) as u32,
                generations: n(9) as u32,
                text: hash(&text),
            };
            let reaction = Reaction {
                source: id.peer_id(),
                module_id: hash(&std::fs::read(&a[1]).unwrap()),
                input: encode(&settings),
                a: 0,
                b: n(3),
                slice: n(4),
                slice_max: n(4), // the scores of a slice are not fused: fixed slices
                fuel_max: 1,
                mem_max: 1,
                nonce: 0,
            };
            println!("reaction={} grains={}", hex(&reaction.id()), n(3).div_ceil(n(4)));
            std::fs::write(&a[10], encode(&id.sign(WorkOrderBody { abi: ABI, reaction }))).unwrap();
        }
        Some("invite") => {
            let (id, g) = (source(), seed());
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
            let invitee = Identity::from_seed(g).peer_id();
            let c = InvitationBody { source: id.peer_id(), invitee, expires: t + n(2) * 86_400, name: a[1].clone() };
            println!("{}", hex(&[&g[..], &encode(&id.sign(c))].concat()));
        }
        _ => panic!("key | public | work-order | learn-order | invite"),
    }
}
