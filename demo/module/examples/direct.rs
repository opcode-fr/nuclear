//! Direct calculation, without a network: `cargo run --release --example direct -- <d> <threads>`.
//! Serves as a reference independent of the split and of the cascade.
use pi_position::{QUEUE, digits, fusion, sum};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn main() {
    let mut a = std::env::args().skip(1).map(|x| x.parse::<u64>().expect("integer"));
    let (d, n) = (a.next().expect("d"), a.next().unwrap_or(4));
    let (end, step, rest) = (d + QUEUE, 10_000_000, AtomicU64::new(0));
    let t = std::time::Instant::now();
    let s = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..n)
            .map(|_| {
                sc.spawn(|| {
                    let mut s = 0;
                    loop {
                        let x = rest.fetch_add(step, Relaxed);
                        if x >= end {
                            return s;
                        }
                        s = fusion(s, sum(d, x, (x + step).min(end)));
                    }
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).fold(0, fusion)
    });
    println!("d={d} digits={} raw={} duration_s={}", digits(s, 14), digits(s, 21), t.elapsed().as_secs());
}
