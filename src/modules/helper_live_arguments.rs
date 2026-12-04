//! helper_live_arguments.py: a call of a helper that takes no parameters, passed the addresses just computed.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

const FAMILY: &str = "helper_live_arguments";
const LIMIT: usize = 36;
const POOL: usize = 4;

fn span_of(c: &[Option<usize>], n: usize) -> (usize, usize) {
    (c[2 * n].unwrap(), c[2 * n + 1].unwrap())
}

/// `pattern.finditer(text, pos, endpos)` for patterns that cannot match empty.
fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let mut out = vec![];
    let mut at = pos;
    while let Some(m) = re.search(t, at) {
        at = m[1].unwrap();
        out.push(m);
        if at > t.len() {
            break;
        }
    }
    out
}

fn find_from(t: &[char], ch: char, start: usize) -> Option<usize> {
    (start..t.len()).find(|&i| t[i] == ch)
}

fn has(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}

/// `permutations(items, count)` in itertools' order.
fn permutations(items: &[Text], count: usize) -> Vec<Vec<Text>> {
    fn go(items: &[Text], count: usize, used: &mut Vec<bool>, cur: &mut Vec<usize>, out: &mut Vec<Vec<Text>>) {
        if cur.len() == count {
            out.push(cur.iter().map(|&i| items[i].clone()).collect());
            return;
        }
        for i in 0..items.len() {
            if !used[i] {
                used[i] = true;
                cur.push(i);
                go(items, count, used, cur, out);
                cur.pop();
                used[i] = false;
            }
        }
    }
    let mut out = vec![];
    if count <= items.len() {
        go(items, count, &mut vec![false; items.len()], &mut vec![], &mut out);
    }
    out
}

/// `variants(source, name, arch='')`: [(family, child)].
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(Text, Text)> {
    if !arch.is_empty() && !arch.starts_with(&cs("mips")) {
        return vec![];
    }
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    // brace = source.find('{', span[0]); -1 reads as 0 where it is used as a start position
    let brace = find_from(source, '{', span.0).unwrap_or(0);
    let clean = blank(source);
    let call_re = rx(&[&cs(r"^[ \t]*(?P<callee>[A-Za-z_]\w*)\([ \t]*\)[ \t]*;")], MULTILINE);
    let assign_re = rx(&[&cs(r"(?<![\w.>])(?P<v>[A-Za-z_]\w*)[ \t]*=(?!=)[ \t]*(?P<rhs>[^;{}]+);")], 0);
    let addr_re = rx(&[&cs(r"\+|->|\bobj\b")], 0);
    let mut out: Vec<(Text, Text)> = vec![];
    let calls: Vec<_> = finditer(&call_re, source, brace, source.len())
        .into_iter()
        .filter(|m| clean[m[2].unwrap()] != ' ')
        .collect();
    for call in calls.iter().take(2) {
        let (cs0, ce) = span_of(call, 0);
        let (ns, ne) = span_of(call, 1);
        let callee: String = source[ns..ne].iter().collect();
        let proto_re = rx(&[&cs(&format!(r"^(?P<head>[^\n=()]*\b{callee})[ \t]*\([ \t]*(?:void)?[ \t]*\)[ \t]*;"))], MULTILINE);
        let prototype = match proto_re.search(&source[..span.0], 0) {
            Some(p) => p,
            None => continue,
        };
        let mut pool: Vec<Text> = vec![];
        for m in finditer(&assign_re, &clean, brace, cs0) {
            let (rs, re_) = span_of(&m, 2);
            let rhs = &clean[rs..re_];
            if addr_re.search(rhs, 0).is_some() && !has(rhs, "()") {
                let (vs, ve) = span_of(&m, 1);
                let v = clean[vs..ve].to_vec();
                pool.retain(|x| *x != v);
                pool.push(v);
            }
        }
        let keep = pool.len().saturating_sub(POOL);
        let pool: Vec<Text> = pool[keep..].to_vec();
        let rev: Vec<Text> = pool.iter().rev().cloned().collect();
        let (ps, pe) = span_of(&prototype, 0);
        let (hs, he) = span_of(&prototype, 1);
        for count in [3usize, 2] {
            for chosen in permutations(&rev, count) {
                let args: Text = chosen.join(&cs(", ")[..]);
                let mut group: Text = source[cs0..ce].to_vec();
                let mut rep: Text = vec![];
                let mut i = 0;
                while i < group.len() {
                    if i + 1 < group.len() && group[i] == '(' && group[i + 1] == ')' {
                        rep.push('(');
                        rep.extend_from_slice(&args);
                        rep.push(')');
                        i += 2;
                    } else {
                        rep.push(group[i]);
                        i += 1;
                    }
                }
                group = rep;
                let mut child: Text = source[..cs0].to_vec();
                child.extend(group);
                child.extend_from_slice(&source[ce..]);
                let mut c2: Text = child[..ps].to_vec();
                c2.extend_from_slice(&source[hs..he]);
                c2.extend(cs("();"));
                c2.extend_from_slice(&child[pe..]);
                out.push((cs(FAMILY), c2));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "helper_live_arguments.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
