//! remainder_in_dividend: a remainder written into a local of its own (`q = a / K; d = a - (q * K);`) when the
//! dividend `a` is dead after it, taken in the dividend's own variable instead (`a -= q * K;`), with `d`'s later
//! reads reading `a`.
//!
//! An N64 game's time-to-digits function (SN GCC 2.7.2 `sn-n64-272-0001 -G0 -mips3 -O1`) splits a count into
//! digits with a chain of these, and the target keeps each remainder in the register its dividend had
//! (`subu $s7,$s7,$v0`): one pseudo per variable, so the in-place form has one pseudo where the draft had two, and
//! global-alloc's priorities (refs over live length) change with it. The draft's three remainder locals, one of them
//! a reused variable, written in place: 325 -> 230, and the match with `memcpy_local_unpin` after it.
//!
//! Children: every eligible remainder of the function rewritten at once (from the last up, so a variable freed by a
//! later rewrite can take an earlier one), then each one alone.

use super::{cs, RustRepairMeta};

const FAMILY: &str = "remainder_in_dividend";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "remainder_in_dividend",
    families: &["remainder_in_dividend"],
    needs: &["source", "name"],
    order: 1507,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_ident) && !s.chars().next().unwrap().is_ascii_digit()
}

fn literal_ok(s: &str) -> bool {
    let s = s.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Byte offsets of whole-word occurrences of `id` in `s`.
fn occurrences(s: &str, id: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = s[from..].find(id) {
        let at = from + p;
        let end = at + id.len();
        let before = at == 0 || !is_ident(b[at - 1] as char);
        let after = end >= b.len() || !is_ident(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = at + id.len().max(1);
    }
    out
}

/// Whether the occurrence of a variable at `at` (length `n`) in `s` is written there.
fn is_write(s: &str, at: usize, n: usize) -> bool {
    let rest = s[at + n..].trim_start();
    let before = s[..at].trim_end();
    if before.ends_with("++") || before.ends_with("--") || before.ends_with('&') {
        return true;
    }
    if rest.starts_with("++") || rest.starts_with("--") {
        return true;
    }
    if rest.starts_with('=') && !rest.starts_with("==") {
        return true;
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="] {
        if rest.starts_with(op) {
            return true;
        }
    }
    false
}

/// The function's body as (index after `{`, index of the matching `}`), in bytes.
fn body(src: &str, name: &str) -> Option<(usize, usize)> {
    for at in occurrences(src, name) {
        let rest = &src[at + name.len()..];
        let t = rest.trim_start();
        if !t.starts_with('(') {
            continue;
        }
        let open = at + name.len() + (rest.len() - t.len());
        let close = matching(src, open, b'(', b')')?;
        let after = &src[close + 1..];
        let a = after.trim_start();
        if a.starts_with('{') {
            let brace = close + 1 + (after.len() - a.len());
            return Some((brace + 1, matching(src, brace, b'{', b'}')?));
        }
    }
    None
}

fn matching(s: &str, open: usize, o: u8, c: u8) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &ch) in s.as_bytes().iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// A remainder statement line: (indent, d, a, q, k).
fn remainder(line: &str) -> Option<(String, String, String, String, String)> {
    let t = line.trim_start();
    let indent = line[..line.len() - t.len()].to_string();
    let t = t.trim_end().strip_suffix(';')?;
    let (d, rhs) = t.split_once('=')?;
    let d = d.trim();
    if !ident_ok(d) || rhs.starts_with('=') {
        return None;
    }
    let (a, prod) = rhs.split_once('-')?;
    let a = a.trim();
    let mut prod = prod.trim();
    if prod.starts_with('(') && prod.ends_with(')') {
        prod = prod[1..prod.len() - 1].trim();
    }
    let (q, k) = prod.split_once('*')?;
    let (q, k) = (q.trim(), k.trim());
    if !ident_ok(a) || !ident_ok(q) || !literal_ok(k) || d == a || q == a || q == d {
        return None;
    }
    Some((indent, d.into(), a.into(), q.into(), k.into()))
}

/// Rewrite the remainder on line `index` of `lines` in place, if eligible. `lines` is the function body.
fn rewrite(lines: &mut Vec<String>, index: usize) -> bool {
    let Some((indent, d, a, q, k)) = remainder(&lines[index]) else { return false };
    // the quotient of the same dividend and divisor, earlier in the body
    let quotient = format!("{q} = {a} / {k};");
    if !lines[..index].iter().any(|l| l.trim() == quotient) {
        return false;
    }
    let after = lines[index + 1..].join("\n");
    if !occurrences(&after, &a).is_empty() {
        return false;
    }
    if occurrences(&after, &d).iter().any(|&at| is_write(&after, at, d.len())) {
        return false;
    }
    lines[index] = format!("{indent}{a} -= {q} * {k};");
    for line in lines[index + 1..].iter_mut() {
        let hits = occurrences(line, &d);
        for &at in hits.iter().rev() {
            line.replace_range(at..at + d.len(), &a);
        }
    }
    // the remainder's own declaration, when nothing reads it any more
    let all = lines.join("\n");
    if occurrences(&all, &d).len() == 1 {
        if let Some(i) = lines.iter().position(|l| {
            let t = l.trim();
            t.ends_with(&format!(" {d};")) && !t.contains('=') && !t.contains(',')
        }) {
            lines.remove(i);
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some((lo, hi)) = body(&src, &name) else { return vec![] };
    let inner = &src[lo..hi];
    let lines: Vec<String> = inner.split('\n').map(String::from).collect();
    let rebuild = |l: &Vec<String>| -> Vec<char> { format!("{}{}{}", &src[..lo], l.join("\n"), &src[hi..]).chars().collect() };
    let mut out: Vec<Vec<char>> = Vec::new();
    let candidates: Vec<usize> = (0..lines.len()).filter(|&i| remainder(&lines[i]).is_some()).collect();
    if candidates.is_empty() {
        return vec![];
    }
    // all at once, from the last up (a rewrite can free a variable an earlier one needs dead)
    let mut all = lines.clone();
    let mut applied = 0;
    for &i in candidates.iter().rev() {
        // earlier lines keep their indices: a rewrite only removes a declaration above them... recompute by text
        let target = lines[i].clone();
        if let Some(j) = all.iter().rposition(|l| *l == target) {
            if rewrite(&mut all, j) {
                applied += 1;
            }
        }
    }
    if applied > 1 {
        out.push(rebuild(&all));
    }
    for &i in &candidates {
        let mut one = lines.clone();
        if rewrite(&mut one, i) {
            let t = rebuild(&one);
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out.truncate(LIMIT);
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "remainder_in_dividend.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| {
            assert_eq!(f, cs(FAMILY));
            t.iter().collect()
        }).collect()
    }

    // The time-to-digits function's tail (SN GCC 2.7.2 -O1): 325 -> 230 with all three in place.
    const DIGITS: &str = "void f(S *s, u32 q4)
{
  u16 a1;
  u16 a0;
  u16 fp;
  u16 d4;
  u16 d5;

  a1 = q4 / 10;
  d4 = q4 - (a1 * 10);
  a0 = a1 / 6;
  d5 = a1 - (a0 * 6);
  fp = a0 / 10;
  q4 = a0 - (fp * 10);
  s->out[0] = fp;
  s->out[1] = q4;
  s->out[2] = d5;
  s->out[3] = d4;
}
";

    #[test]
    fn takes_the_remainders_in_their_dividends() {
        let out = texts(DIGITS);
        assert_eq!(
            out[0],
            "void f(S *s, u32 q4)
{
  u16 a1;
  u16 a0;
  u16 fp;

  a1 = q4 / 10;
  q4 -= a1 * 10;
  a0 = a1 / 6;
  a1 -= a0 * 6;
  fp = a0 / 10;
  a0 -= fp * 10;
  s->out[0] = fp;
  s->out[1] = a0;
  s->out[2] = a1;
  s->out[3] = q4;
}
"
        );
        // alone: the last two are eligible, the first only once the last has freed `q4`
        assert_eq!(out.len(), 3);
        assert!(out[1].contains("  a1 -= a0 * 6;\n") && out[1].contains("  d4 = q4 - (a1 * 10);\n"));
        assert!(out[2].contains("  a0 -= fp * 10;\n  s->out[0] = fp;\n  s->out[1] = a0;\n"));
    }

    #[test]
    fn leaves_live_dividends_alone() {
        // the dividend is read after the remainder
        assert!(texts("void f(u32 a, u8 *o) {\n  u32 q;\n  u32 d;\n  q = a / 10;\n  d = a - (q * 10);\n  o[0] = a;\n  o[1] = d;\n}\n").is_empty());
        // no quotient of the same dividend and divisor
        assert!(texts("void f(u32 a, u32 q, u8 *o) {\n  u32 d;\n  d = a - (q * 10);\n  o[1] = d;\n}\n").is_empty());
        // the remainder local is written again later
        assert!(texts("void f(u32 a, u8 *o) {\n  u32 q;\n  u32 d;\n  q = a / 10;\n  d = a - q * 10;\n  d += 1;\n  o[1] = d;\n}\n").is_empty());
    }
}
