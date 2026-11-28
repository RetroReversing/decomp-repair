//! Python's `difflib.SequenceMatcher(None, a, b, autojunk=False)`: `get_matching_blocks` and `get_opcodes`, with the same
//! tie-breaking (no junk, so the junk-extension steps of `find_longest_match` never fire).
use std::collections::HashMap;
use std::hash::Hash;

pub struct Matcher<'a, T: Hash + Eq> {
    a: &'a [T],
    b: &'a [T],
    b2j: HashMap<&'a T, Vec<usize>>,
}

pub type Op = (&'static str, usize, usize, usize, usize);

impl<'a, T: Hash + Eq> Matcher<'a, T> {
    pub fn new(a: &'a [T], b: &'a [T]) -> Self {
        let mut b2j: HashMap<&T, Vec<usize>> = HashMap::new();
        for (i, e) in b.iter().enumerate() {
            b2j.entry(e).or_default().push(i);
        }
        Matcher { a, b, b2j }
    }

    fn longest(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = self.b2j.get(&self.a[i]) {
                for &j in js {
                    if j < blo { continue; }
                    if j >= bhi { break; }
                    let k = if j > 0 { j2len.get(&(j - 1)).copied().unwrap_or(0) } else { 0 } + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        (besti, bestj, bestsize)
    }

    pub fn matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let (la, lb) = (self.a.len(), self.b.len());
        let mut queue = vec![(0, la, 0, lb)];
        let mut blocks: Vec<(usize, usize, usize)> = vec![];
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.longest(alo, ahi, blo, bhi);
            if k > 0 {
                blocks.push((i, j, k));
                if alo < i && blo < j { queue.push((alo, i, blo, j)); }
                if i + k < ahi && j + k < bhi { queue.push((i + k, ahi, j + k, bhi)); }
            }
        }
        blocks.sort();
        let mut out = vec![];
        let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
        for (n, &(i2, j2, k2)) in blocks.iter().enumerate() {
            if n == 0 { i1 = i2; j1 = j2; k1 = k2; continue; }
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 { out.push((i1, j1, k1)); }
                i1 = i2; j1 = j2; k1 = k2;
            }
        }
        if k1 > 0 { out.push((i1, j1, k1)); }
        out.push((la, lb, 0));
        out
    }

    pub fn opcodes(&self) -> Vec<Op> {
        let (mut i, mut j) = (0usize, 0usize);
        let mut out = vec![];
        for (ai, bj, size) in self.matching_blocks() {
            let tag = if i < ai && j < bj { "replace" } else if i < ai { "delete" } else if j < bj { "insert" } else { "" };
            if !tag.is_empty() { out.push((tag, i, ai, j, bj)); }
            i = ai + size;
            j = bj + size;
            if size > 0 { out.push(("equal", ai, i, bj, j)); }
        }
        out
    }
}
