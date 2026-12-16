//! Rust-only repair: a byte read staged in a local just before the pointer it came from is bumped past it,
//! `t = p[K]; p = p + K; if (a >= t && ...)`, written as the read through the bumped pointer,
//! `p = p + K; if (a >= p[0] && ...)`, with the local's declaration dropped.
//!
//! IDO 5.3 `-O1` (a 67-instruction N64 range test, saved best 52 -> 5; with `byte_stride_record_decay` 0; a hypothesis
//! read from the output, IDO's source is not public): at `-O1` every declared local takes a frame home of its width,
//! `register` ones included, so m2c's `register s32 temp_v` grew the frame from the target's 8 bytes to 16, and the
//! temporary took a register of its own that shifted every later expression temporary by one (`$t2` for `$t1`, ...).
//! The target's `lbu $t1, 7($t0); addiu $t0, $t0, 7` is as1 hoisting the read `0($t0)` above the bump with the offset
//! folded in (as1 fills a load's latency that way), which is what m2c read back as a load before the bump.
//!
//! The child is the same program: the local held `p[K]` from before the bump, which is `p[0]` after it, as long as
//! nothing between the bump and the local's last use writes memory or `p` (no assignment, increment or call there).
//! Every use of the local must lie in the statement right after the bump (an `if`/`while` condition, or one
//! expression statement), the local must be assigned only once and declared alone (`[register] T t;`), and `K`
//! must be the same literal in the read and the bump.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "load_before_bump_fold";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 432,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(word)
}

fn literal(t: &str) -> Option<u64> {
    let t = t.trim().trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    }
}

/// Word-bounded occurrences of `w` in `t[from..to]`, not a member name (`.w`, `->w`).
fn hits(t: &str, w: &str, from: usize, to: usize) -> Vec<usize> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while at < to {
        let Some(p) = t[at..to].find(w) else { break };
        let s = at + p;
        let e = s + w.len();
        let pre = t[..s].trim_end();
        if (s == 0 || !word(b[s - 1])) && (e >= b.len() || !word(b[e])) && !pre.ends_with('.') && !pre.ends_with("->") {
            out.push(s);
        }
        at = e;
    }
    out
}

/// The `)` matching the `(` at `open`.
fn closing(t: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `p[K]` or `*(p + K)` as `(p, K)`.
fn read(t: &str) -> Option<(String, u64)> {
    let t = t.trim();
    if let Some(open) = t.find('[') {
        let (p, rest) = (t[..open].trim(), &t[open + 1..]);
        let k = rest.strip_suffix(']')?;
        return (ident(p) && !k.contains(['[', ']'])).then(|| literal(k).map(|k| (p.to_string(), k))).flatten();
    }
    let inner = t.strip_prefix('*')?.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (p, k) = inner.split_once('+')?;
    let p = p.trim();
    (ident(p)).then(|| literal(k).map(|k| (p.to_string(), k))).flatten()
}

/// `p = p + K` or `p += K` as `(p, K)`.
fn bump(t: &str) -> Option<(String, u64)> {
    let t = t.trim();
    if let Some((p, k)) = t.split_once("+=") {
        let p = p.trim();
        return ident(p).then(|| literal(k).map(|k| (p.to_string(), k))).flatten();
    }
    let (p, rhs) = t.split_once('=')?;
    let p = p.trim();
    let (a, k) = rhs.split_once('+')?;
    (ident(p) && a.trim() == p).then(|| literal(k).map(|k| (p.to_string(), k))).flatten()
}

/// Whether `t` writes memory or a variable: an assignment, an increment, or a call.
fn writes(t: &str) -> bool {
    let b = t.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'=' => {
                let prev = if i > 0 { b[i - 1] } else { b' ' };
                let next = b.get(i + 1).copied().unwrap_or(b' ');
                if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                    return true;
                }
            }
            b'+' | b'-' if b.get(i + 1) == Some(&b[i]) => return true,
            b'(' => {
                let pre = t[..i].trim_end();
                let name_start = pre.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |p| p + 1);
                let name = &pre[name_start..];
                if ident(name) && !matches!(name, "sizeof" | "if" | "while" | "return" | "switch" | "for") {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// The span of one statement starting at `s` (`;` ends it), or `None` across a brace.
fn statement(t: &str, s: usize, end: usize) -> Option<usize> {
    let semi = s + t[s..end].find(';')?;
    (!t[s..semi].contains(['{', '}'])).then_some(semi)
}

/// The range whose text the next statement evaluates first: an `if`/`while` condition, or the statement itself.
fn next_head(t: &str, s: usize, end: usize) -> Option<(usize, usize)> {
    let rest = &t[s..end];
    for kw in ["if", "while"] {
        if rest.starts_with(kw) && !rest.as_bytes().get(kw.len()).map_or(false, |&c| word(c)) {
            let open = s + kw.len() + rest[kw.len()..].find(|c: char| !c.is_whitespace())?;
            if t.as_bytes()[open] != b'(' {
                return None;
            }
            return Some((open, closing(t.as_bytes(), open)?));
        }
    }
    if ["for", "do", "switch", "return", "else", "goto", "case", "default"]
        .iter()
        .any(|kw| rest.starts_with(kw) && !rest.as_bytes().get(kw.len()).map_or(false, |&c| word(c)))
    {
        return None;
    }
    Some((s, statement(t, s, end)?))
}

/// A whole-line span for `s..e` when the line holds nothing else (its newline included), else `s..e` itself.
fn line_span(t: &str, s: usize, e: usize) -> (usize, usize) {
    let start = t[..s].rfind('\n').map_or(0, |p| p + 1);
    let stop = t[e..].find('\n').map_or(t.len(), |p| e + p + 1);
    if t[start..s].trim().is_empty() && t[e..stop].trim().is_empty() {
        (start, stop)
    } else {
        (s, e)
    }
}

/// The declaration `[register] TYPE local;` of `local` in the body: its span, when it declares nothing else.
fn declaration(t: &str, local: &str, opening: usize, end: usize) -> Option<(usize, usize)> {
    for at in hits(t, local, opening + 1, end) {
        let after = t[at + local.len()..end].trim_start();
        if !after.starts_with(';') {
            continue;
        }
        let semi = at + local.len() + t[at + local.len()..end].find(';')?;
        let start = t[..at].rfind([';', '{', '}']).map_or(0, |p| p + 1);
        let decl = t[start..at].trim();
        if decl.is_empty() || decl.contains(['=', ',', '(', ')', '[']) || decl.starts_with("return") || decl.starts_with("goto") {
            continue;
        }
        let first = t[start..at].find(|c: char| !c.is_whitespace()).map_or(at, |p| start + p);
        return Some((first, semi + 1));
    }
    None
}

fn apply(source: &str, edits: &[Edit]) -> Option<String> {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut out = String::new();
    let mut at = 0;
    for (s, e, r) in ordered {
        if s < at {
            return None;
        }
        out.push_str(&source[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&source[at..]);
    Some(out)
}

/// The edits of one fold, `None` when the site does not qualify.
fn fold(t: &str, clean: &str, opening: usize, end: usize, s: usize) -> Option<Vec<Edit>> {
    let semi = statement(clean, s, end)?;
    let (local, rhs) = clean[s..semi].split_once('=')?;
    let local = local.trim();
    if !ident(local) || rhs.starts_with('=') || clean[s..semi].contains("==") {
        return None;
    }
    let (p, k) = read(rhs)?;
    let b0 = s + (semi + 1 - s) + clean[semi + 1..end].find(|c: char| !c.is_whitespace())?;
    let b1 = statement(clean, b0, end)?;
    let (q, k2) = bump(&clean[b0..b1])?;
    if q != p || k2 != k || q == local {
        return None;
    }
    let h0 = b1 + 1 + clean[b1 + 1..end].find(|c: char| !c.is_whitespace())?;
    let (u0, u1) = next_head(clean, h0, end)?;
    if writes(&clean[u0..u1]) {
        return None;
    }
    let (d0, d1) = declaration(clean, local, opening, end)?;
    let decl_at = d0 + clean[d0..d1].rfind(local)?;
    let mut inside = vec![];
    for h in hits(clean, local, opening + 1, end) {
        if h == decl_at || h == s + clean[s..semi].find(local)? {
            continue;
        }
        if h < u0 || h >= u1 {
            return None;
        }
        inside.push(h);
    }
    if inside.is_empty() {
        return None;
    }
    let mut edits: Vec<Edit> = inside.iter().map(|&h| (h, h + local.len(), format!("{p}[0]"))).collect();
    let (l0, l1) = line_span(t, s, semi + 1);
    edits.push((l0, l1, String::new()));
    let (e0, e1) = line_span(t, d0, d1);
    edits.push((e0, e1, String::new()));
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = part.source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    let b = clean.as_bytes();
    let mut folds: Vec<Vec<Edit>> = vec![];
    for i in opening + 1..end {
        // a statement start: the first non-space after `;`, `{` or `}`
        if b[i].is_ascii_whitespace() || !(word(b[i])) || (i > 0 && word(b[i - 1])) {
            continue;
        }
        let prev = clean[..i].trim_end().as_bytes().last().copied().unwrap_or(b'{');
        if !matches!(prev, b';' | b'{' | b'}') {
            continue;
        }
        if let Some(edits) = fold(&text, &clean, opening, end, i) {
            folds.push(edits);
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |edits: &[Edit]| {
        if let Some(child) = apply(&text, edits) {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(FAMILY), child));
            }
        }
    };
    if folds.len() > 1 {
        push(&folds.concat());
    }
    for edits in folds.iter().take(LIMIT) {
        push(edits);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_before_bump_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "s32 f(u8 *arg0, u8 arg1, u8 arg2)\n{\n  register s32 i;\n  register u8 *p;\n  register s32 v;\n\n  for (i = 0; i < *arg0; i++) {\n    p = arg0 + arg0[i + 1] * 3;\n    v = p[7];\n    p = p + 7;\n    if (((s32) arg1 >= v) && ((s32) p[0] + 3 >= arg1) && (arg2 >= p[1])) {\n      return 1;\n    }\n  }\n  return 0;\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn folds_the_read_into_the_bumped_pointer() {
        let out = kids(BEST);
        assert_eq!(out.len(), 1);
        let want = "s32 f(u8 *arg0, u8 arg1, u8 arg2)\n{\n  register s32 i;\n  register u8 *p;\n\n  for (i = 0; i < *arg0; i++) {\n    p = arg0 + arg0[i + 1] * 3;\n    p = p + 7;\n    if (((s32) arg1 >= p[0]) && ((s32) p[0] + 3 >= arg1) && (arg2 >= p[1])) {\n      return 1;\n    }\n  }\n  return 0;\n}\n";
        assert_eq!(out[0], want);
        // `p += K` and `*(p + K)` are the same shape
        let other = BEST.replace("v = p[7];", "v = *(p + 7);").replace("p = p + 7;", "p += 7;");
        assert_eq!(kids(&other).len(), 1);
        assert!(kids(&other)[0].contains("p += 7;\n    if (((s32) arg1 >= p[0])"));
    }

    #[test]
    fn declines_when_the_value_could_differ() {
        // another stride
        assert!(kids(&BEST.replace("p = p + 7;", "p = p + 6;")).is_empty());
        // a call between the bump and the use could write the byte
        assert!(kids(&BEST.replace("(arg2 >= p[1])", "(arg2 >= g(p))")).is_empty());
        // a use in a later statement
        let later = BEST.replace("      return 1;", "      return v;");
        assert!(kids(&later).is_empty());
        // declared together with another local
        let shared = BEST.replace("  register s32 v;\n", "  s32 v, w;\n");
        assert!(kids(&shared).is_empty());
        // assigned twice
        let twice = BEST.replace("    p = arg0 +", "    v = 0;\n    p = arg0 +");
        assert!(kids(&twice).is_empty());
    }
}
