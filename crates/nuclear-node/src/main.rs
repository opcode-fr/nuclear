//! `nuclear`: the native daemon, gluon, source, coordinator or relay.
//!
//! ```text
//! nuclear gluon  --follow <PeerId> [--channels N] [--once] [internet] [common]
//! nuclear source --module <f.wasm> --a A --b B --slice T [--slice-max T] [--fuel F] [--mem PAGES]
//!                [verification] [--reputation <file>] [--fanout N]
//!                [--coordinators N] [--coord-threshold R] [--delegation-lease-ms MS]
//!                [--listen IP:PORT] [--announce IP]
//!                [internet] [--relay-wss wss://…] [--no-direct] [common]
//! nuclear coordinator --follow <PeerId> [verification] [--fanout N] [--once]
//!                [--listen IP:PORT] [--announce IP] [internet] [--no-direct] [common]
//! nuclear relay  [--listen IP:PORT] [--proxy IP,…] [--max-connections N] [--max-per-ip N]
//!                [--max-circuits-to N] [--max-circuits-from N] [--circuit-s S] [--circuit-mb MB]
//!                [--key <file>]                    (feature `relay` only)
//! verification: [--threshold R] [--p-ppm P] [--lease-ms MS] [--channels N]
//! internet: [--relay ws://host:port] [--ping auto|always]
//! common:   [--key <file>] [--photon-port PORT]
//! ```
//!
//! Without `--key`, the key is ephemeral (new identity at each launch).
//! Verification by the source (design § 5.1): `--threshold` = `R` (300), `--p-ppm`
//! = `p` in millionths (20,000, i.e. 2%), `--channels` = compute channels of the
//! source for the votes that no trusted gluon can give (1); `--reputation` keeps
//! the reputation and the banned from one reaction to the next (§ 5.2).
//! Slices (§ 4.4): `--slice` = calibration grain, `--slice-max` = maximum size of
//! a nucleon (16 grains); between the two, the size follows the measured rate of
//! each gluon. `--fuel` is the fuel of one grain.
//! Cascade (§ 3.3 bis, § 4.1): `--coordinators` = open delegations at most (0: a
//! star), `--coord-threshold` = `R_coord` (10,000), `--fanout` = direct children
//! at most (100); the lease of a delegation is `--delegation-lease-ms` (10 s). A
//! coordinator follows a source, receives a range from it and serves it to its
//! gluons with the same verification.
//! A gluon serves only the source it is pointed at (opt-in, design § 6.3),
//! directly or through a coordinator whose delegation chain goes back to it.
//! With `--relay`, the gluon follows its source's photons on the relay instead of
//! multicast, and the source becomes reachable there by circuit (§ 6.4).

mod control;
mod coordinator;
mod gluon;
mod node;
#[cfg(feature = "relay")]
mod relay;
mod source;

use std::collections::BTreeMap;
use std::process::ExitCode;

use nuclear_core::scheduler::Params;
use nuclear_net::Identity;
use nuclear_net::relay::Ping;

type Error = Box<dyn std::error::Error>;

/// Options `--key value`; `--flag` without a value is "".
struct Args(BTreeMap<String, String>);

impl Args {
    fn read(raw: &[String]) -> Result<Self, Error> {
        let mut m = BTreeMap::new();
        let mut it = raw.iter().peekable();
        while let Some(a) = it.next() {
            let k = a.strip_prefix("--").ok_or_else(|| format!("unexpected argument: {a}"))?;
            let v = match it.peek() {
                Some(v) if !v.starts_with("--") => it.next().unwrap().clone(),
                _ => String::new(),
            };
            m.insert(k.to_string(), v);
        }
        Ok(Args(m))
    }

    fn text(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(String::as_str)
    }

    fn required(&self, k: &str) -> Result<&str, Error> {
        self.text(k).filter(|v| !v.is_empty()).ok_or_else(|| format!("--{k} missing").into())
    }

    fn number<T: std::str::FromStr>(&self, k: &str, default: T) -> Result<T, Error> {
        match self.text(k) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| format!("--{k}: number expected, not \"{v}\"").into()),
        }
    }

    fn flag(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }

    /// `--relay` and `--ping`: the relay to reach, if there is one.
    fn relay(&self) -> Result<Option<(String, Ping)>, Error> {
        let Some(url) = self.text("relay").filter(|v| !v.is_empty()) else { return Ok(None) };
        let ping = match self.text("ping").unwrap_or("auto") {
            "auto" => Ping::Auto,
            "always" => Ping::Always,
            v => return Err(format!("--ping: auto or always, not \"{v}\"").into()),
        };
        Ok(Some((url.to_string(), ping)))
    }

    /// Verification settings (design § 5.1), fresh draw secret.
    fn params(&self) -> Result<Params, Error> {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        let default = Params::design(secret);
        Ok(Params {
            threshold: self.number("threshold", default.threshold)?,
            p_ppm: self.number::<u32>("p-ppm", default.p_ppm)?.min(1_000_000),
            lease_ms: self.number("lease-ms", default.lease_ms)?,
            source_channels: self.number::<u32>("channels", default.source_channels)?.clamp(1, 256),
            ..default
        })
    }

    fn identity(&self) -> Result<Identity, Error> {
        Ok(match self.text("key") {
            Some(f) if !f.is_empty() => Identity::from_file(f.as_ref())?,
            _ => Identity::generate()?,
        })
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let r = match raw.first().map(String::as_str) {
        Some("gluon") => Args::read(&raw[1..]).and_then(|a| gluon::launch(&a)),
        Some("source") => Args::read(&raw[1..]).and_then(|a| source::launch(&a)),
        Some("coordinator") => Args::read(&raw[1..]).and_then(|a| coordinator::launch(&a)),
        #[cfg(feature = "relay")]
        Some("relay") => Args::read(&raw[1..]).and_then(|a| relay::launch(&a)),
        _ => Err("usage: nuclear gluon|source|coordinator|relay [options] (see the header of main.rs)".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nuclear: {e}");
            ExitCode::FAILURE
        }
    }
}
