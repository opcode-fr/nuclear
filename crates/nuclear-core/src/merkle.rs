//! Committed fusion tree (design § 3.4, § 4.6, § 5.6): a coordinator's commitment to the
//! pions of its range **and** to each of its fusions, and the proof that a leaf is in it.
//!
//! Merkle tree over BLAKE3 in which each inner node also carries its range `[a, b)` and the
//! hash of its partial result (the fusion of its two children): leaf `H(0x00 ‖ f)`, node
//! `H(0x01 ‖ left ‖ right ‖ a ‖ b ‖ H(partial))`. The prefixes prevent passing off an inner
//! node as a leaf; the split is that of RFC 6962 (§ 2.1), at the largest power of two
//! strictly less than the number of leaves.
//!
//! A proof gives, for each sibling on the path, its value, its range and its partial result.
//! The verifier climbs the path, redoing each fusion, and arrives at the signed root, the
//! delegated range and the hash of the announced result. A coordinator that lies about a
//! fusion (or a range) must therefore lie at a precise node of the tree, and any audit whose
//! path passes under that node contradicts it: it is seen with a probability equal to the
//! share of the range that the node covers, like a wrong leaf.

use borsh::{BorshDeserialize, BorshSerialize};

use crate::Hash32;

/// Maximum siblings on a path (the tree of a range of 2⁶⁴ nucleons).
pub const PATH_MAX: usize = 64;

pub fn leaf_value(f: &Hash32) -> Hash32 {
    let mut h = blake3::Hasher::new();
    h.update(&[0]);
    h.update(f);
    *h.finalize().as_bytes()
}

fn node_value(g: &Hash32, d: &Hash32, a: u64, b: u64, partial: &[u8]) -> Hash32 {
    let mut h = blake3::Hasher::new();
    h.update(&[1]);
    h.update(g);
    h.update(d);
    h.update(&a.to_le_bytes());
    h.update(&b.to_le_bytes());
    h.update(&crate::hash(partial));
    *h.finalize().as_bytes()
}

/// Largest power of two strictly less than `n` (n ≥ 2).
fn cutoff(n: usize) -> usize {
    debug_assert!(n >= 2);
    1 << (usize::BITS - 1 - (n - 1).leading_zeros())
}

/// A sibling on the path of a proof.
#[derive(BorshSerialize, BorshDeserialize, Clone, PartialEq, Eq, Debug)]
pub struct Sibling {
    pub value: Hash32,
    pub a: u64,
    pub b: u64,
    pub partial: Vec<u8>,
}

/// A leaf to commit: the hash of the signed object ([`crate::leaf`]), its range and its
/// result.
pub struct Leaf {
    pub hash: Hash32,
    pub a: u64,
    pub b: u64,
    pub partial: Vec<u8>,
}

struct Node {
    value: Hash32,
    a: u64,
    b: u64,
    partial: Vec<u8>,
    /// Children (indexes in `nodes`), or number of the leaf.
    sub: Sub,
}

enum Sub {
    Leaf(usize),
    Children(usize, usize),
}

/// The tree of a range, kept by the coordinator to answer audits.
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// Builds the tree of contiguous leaves, in range order, fusing each pair of children
    /// (`n − 1` fusions, like a fold).
    pub fn build<E>(leaves: Vec<Leaf>, mut fuse: impl FnMut(&[u8], &[u8]) -> Result<Vec<u8>, E>) -> Result<Tree, E> {
        assert!(!leaves.is_empty(), "a range has at least one nucleon");
        debug_assert!(leaves.windows(2).all(|w| w[0].b == w[1].a));
        let mut nodes = Vec::with_capacity(2 * leaves.len());
        let mut f: Vec<Option<Leaf>> = leaves.into_iter().map(Some).collect();
        built(&mut nodes, &mut f, 0, &mut fuse)?;
        Ok(Tree { nodes })
    }

    fn node_root(&self) -> &Node {
        self.nodes.last().expect("at least one leaf")
    }

    pub fn root(&self) -> Hash32 {
        self.node_root().value
    }

    /// The result of the whole range (the fusion at the root).
    pub fn result(&self) -> &[u8] {
        &self.node_root().partial
    }

    pub fn range(&self) -> (u64, u64) {
        (self.node_root().a, self.node_root().b)
    }

    /// The leaf that covers position `x` (its number) and the siblings of its path, from the
    /// leaf to the root.
    pub fn proof(&self, x: u64) -> Option<(usize, Vec<Sibling>)> {
        let mut k = self.nodes.len() - 1;
        if !(self.nodes[k].a <= x && x < self.nodes[k].b) {
            return None;
        }
        let mut siblings = Vec::new();
        loop {
            match self.nodes[k].sub {
                Sub::Leaf(i) => {
                    siblings.reverse();
                    return Some((i, siblings));
                }
                Sub::Children(g, d) => {
                    let (next, sibling) = if x < self.nodes[g].b { (g, d) } else { (d, g) };
                    let f = &self.nodes[sibling];
                    siblings.push(Sibling { value: f.value, a: f.a, b: f.b, partial: f.partial.clone() });
                    k = next;
                }
            }
        }
    }

    /// Bench of the lying coordinator (feature `cheater` of `nuclear-node`): replaces the
    /// result of the root and recommits the root to this wrong result.
    #[doc(hidden)]
    pub fn forge_root(&mut self, wrong: Vec<u8>) {
        let n = self.nodes.len();
        let (a, b) = self.range();
        let value = match self.nodes[n - 1].sub {
            Sub::Children(g, d) => node_value(&self.nodes[g].value, &self.nodes[d].value, a, b, &wrong),
            Sub::Leaf(_) => self.nodes[n - 1].value,
        };
        let r = &mut self.nodes[n - 1];
        r.value = value;
        r.partial = wrong;
    }
}

/// Builds the subtree of the leaves `f` (the first one is leaf number `first`); returns the
/// index of its root.
fn built<E>(
    nodes: &mut Vec<Node>,
    f: &mut [Option<Leaf>],
    first: usize,
    fuse: &mut impl FnMut(&[u8], &[u8]) -> Result<Vec<u8>, E>,
) -> Result<usize, E> {
    if f.len() == 1 {
        let x = f[0].take().expect("each leaf once");
        nodes.push(Node { value: leaf_value(&x.hash), a: x.a, b: x.b, partial: x.partial, sub: Sub::Leaf(first) });
        return Ok(nodes.len() - 1);
    }
    let k = cutoff(f.len());
    let (left, right) = f.split_at_mut(k);
    let g = built(nodes, left, first, fuse)?;
    let d = built(nodes, right, first + k, fuse)?;
    let partial = fuse(&nodes[g].partial, &nodes[d].partial)?;
    let (a, b) = (nodes[g].a, nodes[d].b);
    let value = node_value(&nodes[g].value, &nodes[d].value, a, b, &partial);
    nodes.push(Node { value, a, b, partial, sub: Sub::Children(g, d) });
    Ok(nodes.len() - 1)
}

/// The top of a climbed path: value, range and partial result.
#[derive(Debug, PartialEq, Eq)]
pub struct Top {
    pub value: Hash32,
    pub a: u64,
    pub b: u64,
    pub partial: Vec<u8>,
}

/// Climbs the path of a leaf (`hash` of the signed object, range, result) through its
/// `siblings`, redoing each fusion. `None` if two ranges are not adjacent, if the path is
/// too long or if a fusion fails.
pub fn climb(
    hash: &Hash32,
    (a, b): (u64, u64),
    partial: Vec<u8>,
    siblings: &[Sibling],
    mut fuse: impl FnMut(&[u8], &[u8]) -> Option<Vec<u8>>,
) -> Option<Top> {
    if siblings.len() > PATH_MAX || a >= b {
        return None;
    }
    let mut s = Top { value: leaf_value(hash), a, b, partial };
    for f in siblings {
        let (g, d, ga, db) = if f.b == s.a && f.a < f.b {
            (&f.value, &s.value, f.a, s.b)
        } else if s.b == f.a && f.a < f.b {
            (&s.value, &f.value, s.a, f.b)
        } else {
            return None;
        };
        let partial = if f.b == s.a { fuse(&f.partial, &s.partial)? } else { fuse(&s.partial, &f.partial)? };
        s = Top { value: node_value(g, d, ga, db, &partial), a: ga, b: db, partial };
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaves of range `[10·i, 10·i + 10)`, result = one byte `i`.
    fn leaves(n: usize) -> Vec<Leaf> {
        (0..n)
            .map(|i| Leaf {
                hash: crate::hash(&(i as u64).to_le_bytes()),
                a: 10 * i as u64,
                b: 10 * i as u64 + 10,
                partial: vec![i as u8],
            })
            .collect()
    }

    /// Test fusion: concatenation (associative, like the digits of π).
    fn concat(g: &[u8], d: &[u8]) -> Result<Vec<u8>, ()> {
        Ok([g, d].concat())
    }

    fn tree(n: usize) -> Tree {
        Tree::build(leaves(n), concat).unwrap()
    }

    fn climbed(a: &Tree, x: u64) -> Option<Top> {
        let (i, siblings) = a.proof(x)?;
        let f = &leaves(i + 1)[i];
        climb(&f.hash, (f.a, f.b), f.partial.clone(), &siblings, |g, d| concat(g, d).ok())
    }

    #[test]
    fn every_leaf_climbs_to_the_root() {
        for n in 1..40 {
            let a = tree(n);
            assert_eq!(a.result(), (0..n as u8).collect::<Vec<_>>(), "fold of the whole range");
            assert_eq!(a.range(), (0, 10 * n as u64));
            for x in (0..10 * n as u64).step_by(7) {
                let s = climbed(&a, x).unwrap();
                assert_eq!((s.value, s.a, s.b), (a.root(), 0, 10 * n as u64), "n={n} x={x}");
                assert_eq!(s.partial, a.result());
            }
            assert!(a.proof(10 * n as u64).is_none(), "out of range");
        }
    }

    #[test]
    fn wrong_sibling_or_leaf_does_not_climb() {
        let a = tree(9);
        let (i, siblings) = a.proof(42).unwrap();
        assert_eq!(i, 4);
        let f = &leaves(9)[4];
        let fus = |g: &[u8], d: &[u8]| concat(g, d).ok();
        let ok = climb(&f.hash, (f.a, f.b), f.partial.clone(), &siblings, fus).unwrap();
        assert_eq!(ok.value, a.root());
        // Wrong leaf result: the root changes (the partial goes into each node).
        let r = climb(&f.hash, (f.a, f.b), vec![99], &siblings, fus).unwrap();
        assert_ne!(r.value, a.root());
        // Wrong partial of a sibling: same.
        let mut wrong = siblings.clone();
        wrong[1].partial = vec![7, 7];
        assert_ne!(climb(&f.hash, (f.a, f.b), f.partial.clone(), &wrong, fus).unwrap().value, a.root());
        // Ranges that are not adjacent, or leaf in another place: refused.
        let mut wrong = siblings.clone();
        wrong[0].a += 1;
        wrong[0].b += 1;
        assert!(climb(&f.hash, (f.a, f.b), f.partial.clone(), &wrong, fus).is_none());
        assert!(climb(&f.hash, (f.a + 10, f.b + 10), f.partial.clone(), &siblings, fus).is_none());
    }

    #[test]
    fn forged_root_contradicted_by_every_path() {
        let mut a = tree(6);
        let true_one = a.root();
        a.forge_root(vec![0xff]);
        assert_ne!(a.root(), true_one);
        let s = climbed(&a, 15).unwrap();
        assert_ne!(s.value, a.root(), "the path redoes the true fusion");
        assert_eq!(s.value, true_one);
    }

    #[test]
    fn an_inner_node_does_not_pass_for_a_leaf() {
        let a = tree(2);
        let f = leaves(2);
        let internal = node_value(&leaf_value(&f[0].hash), &leaf_value(&f[1].hash), 0, 20, &[0, 1]);
        assert_eq!(internal, a.root());
        assert_ne!(leaf_value(&internal), a.root());
    }

    #[test]
    fn frozen_vector() {
        // Two leaves: H(1 ‖ H(0 ‖ f0) ‖ H(0 ‖ f1) ‖ 0 ‖ 20 ‖ H([0, 1])), recomputed by hand.
        let f = leaves(2);
        let fe = |x: &Hash32| {
            let mut o = vec![0u8];
            o.extend(x);
            crate::hash(&o)
        };
        let mut n = vec![1u8];
        n.extend(fe(&f[0].hash));
        n.extend(fe(&f[1].hash));
        n.extend(0u64.to_le_bytes());
        n.extend(20u64.to_le_bytes());
        n.extend(crate::hash(&[0, 1]));
        assert_eq!(tree(2).root(), crate::hash(&n));
    }
}
