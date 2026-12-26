//! later_local_phases.py: acyclic, dominated live regions for an unescaped scalar.
use super::{cs, escape, rx};
use std::collections::{BTreeSet, HashMap};

const LIMIT: usize = 64;

/// One CFG node as the Python reads it (`flow.nodes[i]`): its span in the cleaned text and its edges and name sets.
pub struct Node {
    pub start: isize,
    pub end: isize,
    pub successors: Vec<isize>,
    pub defines: Vec<Vec<char>>,
    pub live: Vec<Vec<char>>,
}

struct Walk<'a> {
    clean: &'a [char],
    nodes: &'a [Node],
    index: isize,
    variable: &'a [char],
    dominators: &'a HashMap<isize, Vec<isize>>,
    update: crate::pyre::Regex,
    visited: BTreeSet<usize>,
    active: BTreeSet<usize>,
}

impl<'a> Walk<'a> {
    /// `Err(())`: the Python would raise (a node index outside `flow.nodes`, or a negative one) -- left to the Python.
    fn walk(&mut self, current: isize) -> Result<bool, ()> {
        let idx = |c: isize, len: usize| -> Result<usize, ()> { if c < 0 || c as usize >= len { Err(()) } else { Ok(c as usize) } };
        let dominated = self.dominators.get(&current).map_or(false, |d| d.contains(&self.index));
        if (current >= 0 && self.active.contains(&(current as usize))) || self.visited.len() >= LIMIT || !dominated {
            return Ok(false);
        }
        let cur = idx(current, self.nodes.len())?;
        if self.visited.contains(&cur) {
            return Ok(true);
        }
        let node = &self.nodes[cur];
        if current != self.index {
            // Python slice `clean[start:end]`: negative bounds count from the end.
            let n = self.clean.len() as isize;
            let fix = |v: isize| -> isize { if v < 0 { (v + n).max(0) } else { v.min(n) } };
            let (s, e) = (fix(node.start), fix(node.end));
            let text: &[char] = if s < e { &self.clean[s as usize..e as usize] } else { &[] };
            if node.defines.iter().any(|d| d == self.variable) || self.update.search(text, 0).is_some() {
                return Ok(false);
            }
        }
        self.visited.insert(cur);
        self.active.insert(cur);
        for &child in &node.successors {
            let c = idx(child, self.nodes.len())?;
            if self.nodes[c].live.iter().any(|l| l == self.variable) && !self.walk(child)? {
                return Ok(false);
            }
        }
        self.active.remove(&cur);
        Ok(true)
    }
}

/// `region(flow, index, variable, dominators)`; `None`: the Python raises (index outside the graph), keep the Python.
pub fn region(clean: &[char], nodes: &[Node], index: isize, variable: &[char], dominators: &HashMap<isize, Vec<isize>>) -> Option<Vec<usize>> {
    let v = escape(variable);
    let update = rx(
        &[&cs(r"\b"), &v, &cs(r"\s*(?:[+\-*/%&|^]=|\+\+|--)|(?:\+\+|--)\s*\b"), &v, &cs(r"\b")],
        0,
    );
    let mut w = Walk { clean, nodes, index, variable, dominators, update, visited: BTreeSet::new(), active: BTreeSet::new() };
    if w.walk(index).ok()? {
        let mut out: Vec<usize> = w.visited.into_iter().collect();
        out.sort_by_key(|&n| nodes[n].start);
        // `a = t - 10; if (t < 10) a = 0; use(a);`: the use is dominated by the first set and takes the second one's value
        // too, over a path that is not in the region. Giving only the region another local would lose that value.
        let live = |n: usize| nodes[n].live.iter().any(|l| l == variable);
        let inside = |n: usize| out.contains(&n) && n as isize != index;
        let entered = nodes.iter().enumerate().any(|(from, node)| !out.contains(&from) && node.successors.iter().any(|&to| to >= 0 && inside(to as usize) && live(to as usize)));
        if entered {
            return Some(vec![]);
        }
        Some(out)
    } else {
        Some(vec![])
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "later_local_phases.region" => {
            // flow = [clean, [[start, end, [successors], [defines], [live]], ...]]
            let flow = items(a[0]);
            let clean = text(flow[0]);
            let nodes: Vec<Node> = items(flow[1])
                .iter()
                .map(|n| {
                    let f = items(n);
                    Node {
                        start: int(f[0]),
                        end: int(f[1]),
                        successors: items(f[2]).iter().map(|x| int(x)).collect(),
                        defines: items(f[3]).iter().map(|x| text(x)).collect(),
                        live: items(f[4]).iter().map(|x| text(x)).collect(),
                    }
                })
                .collect();
            let mut doms = HashMap::new();
            for d in items(a[3]) {
                let kv = items(d);
                doms.insert(int(kv[0]), items(kv[1]).iter().map(|x| int(x)).collect());
            }
            Some(region(&clean, &nodes, int(a[1]), &text(a[2]), &doms).map_or("ni".into(), |v| list(&v, |x| x.to_string())))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(span: (isize, isize), to: &[isize], defines: &str, live: &str) -> Node {
        let names = |t: &str| t.split_whitespace().map(cs).collect::<Vec<_>>();
        Node { start: span.0, end: span.1, successors: to.to_vec(), defines: names(defines), live: names(live) }
    }

    /// 0: `a = t;`, 1: `if (t)`, 2: `a = 0;`, 3: `use(a);`
    #[test]
    fn a_use_another_set_reaches_is_no_region() {
        let text = cs("a = t; if (t) a = 0; use(a);");
        let dom: HashMap<isize, Vec<isize>> = [(0, vec![0]), (1, vec![0, 1]), (2, vec![0, 1, 2]), (3, vec![0, 1, 3])].into_iter().collect();
        let set = |second: &str| vec![node((0, 6), &[1], "a", "t"), node((7, 13), &[2, 3], "", "a t"), node((14, 20), &[3], second, if second.is_empty() { "a" } else { "" }), node((21, 28), &[], "", "a")];
        assert_eq!(region(&text, &set("a"), 0, &cs("a"), &dom), Some(vec![]));
        let text = cs("a = t; if (t) b = 0; use(a);");
        assert_eq!(region(&text, &set(""), 0, &cs("a"), &dom), Some(vec![0, 1, 2, 3]));
    }
}
