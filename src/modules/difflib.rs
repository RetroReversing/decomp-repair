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
        self.anchored_longest(alo, ahi, blo, bhi)
            .unwrap_or_else(|| self.longest_unanchored(alo, ahi, blo, bhi))
    }

    /// Source composition often compares long token streams with one local edit.
    /// Use a shared anchor only when it determines the same match as the full search.
    fn anchored_longest(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> Option<(usize, usize, usize)> {
        const ANCHOR_LEN: usize = 8;
        let left = &self.a[alo..ahi];
        let right = &self.b[blo..bhi];
        if left.len().min(right.len()) < 256 {
            return None;
        }

        let prefix = left.iter().zip(right).take_while(|(a, b)| a == b).count();
        if prefix == left.len().min(right.len()) {
            return Some((alo, blo, prefix));
        }
        let suffix = left.iter().rev().zip(right.iter().rev()).take_while(|(a, b)| a == b).count();
        let lower_bound = prefix.max(suffix);

        // Any match of at least lower_bound tokens contains this interval on the left.
        // A unique occurrence of an anchor from it on the right therefore fixes the
        // alignment even for ties. Extending that occurrence gives the exact longest match.
        let first = ahi - lower_bound;
        let last = (alo + lower_bound).checked_sub(ANCHOR_LEN)?;
        for i in first..=last {
            let Some(positions) = self.b2j.get(&self.a[i]) else { continue };
            let lo = positions.partition_point(|&j| j < blo);
            let hi = positions.partition_point(|&j| j <= bhi - ANCHOR_LEN);
            if lo == hi || hi - lo > 16 {
                continue;
            }
            let anchor = &self.a[i..i + ANCHOR_LEN];
            let mut matches = positions[lo..hi]
                .iter()
                .copied()
                .filter(|&j| &self.b[j..j + ANCHOR_LEN] == anchor);
            let Some(j) = matches.next() else { continue };
            if matches.next().is_some() {
                continue;
            }
            let before = self.a[alo..i].iter().rev()
                .zip(self.b[blo..j].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let after = self.a[i + ANCHOR_LEN..ahi].iter()
                .zip(&self.b[j + ANCHOR_LEN..bhi])
                .take_while(|(a, b)| a == b)
                .count();
            return Some((i - before, j - before, before + ANCHOR_LEN + after));
        }
        None
    }

    fn longest_unanchored(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> (usize, usize, usize) {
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


#[cfg(test)]
mod tests {
    use super::Matcher;

    #[test]
    fn anchors_preserve_the_longest_match_around_long_local_edits() {
        let base: Vec<_> = (0..600).map(|i| if i % 3 == 0 { 0 } else { i }).collect();
        for range in [50..54, 460..462, 310..319] {
            for replacement in [&[][..], &[800, 801][..], &[801, 800, 7, 17, 2, 60][..]] {
                let mut child = base.clone();
                child.splice(range.clone(), replacement.iter().copied());
                let m = Matcher::new(&base, &child);
                assert_eq!(
                    m.anchored_longest(0, base.len(), 0, child.len()),
                    Some(m.longest_unanchored(0, base.len(), 0, child.len())),
                    "changed {range:?} to {replacement:?}",
                );
            }
        }
    }

    #[test]
    fn repeated_alternatives_keep_the_original_tie_break() {
        let mut base = vec![0; 300];
        base.push(1);
        base.extend(std::iter::repeat_n(0, 300));
        let mut child = vec![0; 301];
        child.push(2);
        child.extend(std::iter::repeat_n(0, 300));
        let m = Matcher::new(&base, &child);
        assert_eq!(m.anchored_longest(0, base.len(), 0, child.len()), None);
        assert_eq!(
            m.longest(0, base.len(), 0, child.len()),
            m.longest_unanchored(0, base.len(), 0, child.len()),
        );
    }

    #[test]
    fn full_shared_prefix_uses_earliest_location() {
        let base = vec![0; 260];
        let child = vec![0; 520];
        let m = Matcher::new(&base, &child);
        assert_eq!(m.anchored_longest(0, base.len(), 0, child.len()), Some((0, 0, 260)));
        assert_eq!(m.longest_unanchored(0, base.len(), 0, child.len()), (0, 0, 260));
    }
}
