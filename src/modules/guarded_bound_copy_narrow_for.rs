//! guarded_bound_copy_narrow_for: a guarded `do`/`while` whose test masks a reused wide counter against a copy of
//! the guard's bound (`C = 0; ... if (B != 0) { K = B; do { ... C += 1; ... } while ((u32) (C & 0xFF) < K); }`),
//! written as the narrow counter's own `for` loop (`u8 i; ... for (i = 0; i < B; i++) { ... }`), with the
//! statement fences inside the body opened and the block's constant locals declared at the function's entry.
//!
//! The steps only pay off together, so the whole set is one child. A KMC GCC 2.7.2 `-O1 -g` display-list builder
//! (432 instructions) went 40 -> 1334 -> 360 -> 0 along them and only the last state is exact:
//! - The `for` loop's copied exit test computes `zero_extend (B)` before `NOTE_INSN_LOOP_BEG`; cse.c's
//!   `cse_around_loop` / `cse_set_around_loop` then replaces the loop's own `zero_extend (B)` (the bound, marked
//!   `REG_LOOP_TEST_P`) by a copy of the test's register. The bound is therefore read once (`lbu; beqz; move`), the
//!   spilled parameter keeps three references and stays on the stack, and the bound's register carries no
//!   preference for the parameter's incoming register (global.c `expand_preferences` only spreads preferences
//!   along a dying source that does not conflict with its copy; here the test register is still live).
//!   In the dumps: the copy `(set (reg/s K) (reg T))` appears first in the `.cse` dump of the exact source.
//! - That CSE pass only runs when the whole loop body is one CSE block ending at the loop's `NOTE_INSN_LOOP_END`.
//!   A `do { } while (0)` or `while (0) { }` fence inside the body emits its own loop notes, ends the block early
//!   and turns it off (each fence alone: 0 -> 1049).
//! - A block-local `s16 v = 0x19;` before the loop is set before the counter's zero and the guard, where the
//!   target materialises the constant in the loop's preheader; declared at the function's entry (with a call
//!   between, CSE no longer knows its value in the loop block) loop.c hoists it to the preheader (360 -> 0).
//! The mechanism lines are read from the `-da` dumps of the two sources (cse.c / global.c of gcc-2.7.2); treat the
//! rest as a hypothesis checked on one function.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_bound_copy_narrow_for",
    families: &["guarded_bound_copy_narrow_for"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_bound_copy_narrow_for";

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    let mut it = t.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(is_word)
}

/// Positions of `word` as a whole word in `t`.
fn words(t: &[char], word: &str) -> Vec<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    if w.is_empty() || t.len() < w.len() {
        return out;
    }
    for i in 0..=t.len() - w.len() {
        if t[i..i + w.len()] == w[..]
            && (i == 0 || !is_word(t[i - 1]))
            && (i + w.len() == t.len() || !is_word(t[i + w.len()]))
        {
            out.push(i);
        }
    }
    out
}

fn skip_ws(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn skip_ws_back(t: &[char], mut i: usize) -> usize {
    while i > 0 && t[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

/// The index just past the bracket that closes `t[open]`.
fn close(t: &[char], open: usize) -> Option<usize> {
    let (o, c) = (t[open], if t[open] == '(' { ')' } else { '}' });
    let mut depth = 0i64;
    for (i, &ch) in t.iter().enumerate().skip(open) {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn keyword_at(t: &[char], i: usize, kw: &str) -> bool {
    let k: Vec<char> = kw.chars().collect();
    i + k.len() <= t.len()
        && t[i..i + k.len()] == k[..]
        && (i == 0 || !is_word(t[i - 1]))
        && (i + k.len() == t.len() || !is_word(t[i + k.len()]))
}

fn squeeze(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

fn parse_mask(t: &str) -> Option<u64> {
    let t = t.trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// `[(u32)] (C & MASK) < K` with the spaces and parentheses gone: (C, MASK, K).
fn masked_test(cond: &[char]) -> Option<(String, u64, String)> {
    let mut sq = squeeze(cond);
    for cast in ["(u32)", "(s32)", "(unsignedint)", "(int)"] {
        sq = sq.replace(cast, "");
    }
    let flat: String = sq.chars().filter(|&c| c != '(' && c != ')').collect();
    let (lhs, k) = flat.split_once('<')?;
    let (c, mask) = lhs.split_once('&')?;
    if !is_ident(c) || !is_ident(k) {
        return None;
    }
    Some((c.to_string(), parse_mask(mask)?, k.to_string()))
}

/// `B != 0`, `B > 0` or `B`: B.
fn guard_bound(cond: &[char]) -> Option<String> {
    let mut flat = squeeze(cond);
    while flat.starts_with('(') && flat.ends_with(')') {
        flat = flat[1..flat.len() - 1].to_string();
    }
    let b = flat.strip_suffix("!=0").or_else(|| flat.strip_suffix(">0")).unwrap_or(&flat);
    let b = b.trim_start_matches('(').trim_end_matches(')');
    is_ident(b).then(|| b.to_string())
}

/// Removes `do { X } while (0);` (keeping X) and `while (0) { }` / `while (0);` from a loop body.
fn open_fences(body: &[char]) -> (Vec<char>, bool) {
    let mut t = body.to_vec();
    let mut changed = false;
    'again: loop {
        let b = blank(&t);
        for i in 0..b.len() {
            if keyword_at(&b, i, "do") {
                let o = skip_ws(&b, i + 2);
                if o >= b.len() || b[o] != '{' {
                    continue;
                }
                let Some(e) = close(&b, o) else { continue };
                let w = skip_ws(&b, e);
                if !keyword_at(&b, w, "while") {
                    continue;
                }
                let p = skip_ws(&b, w + 5);
                if p >= b.len() || b[p] != '(' {
                    continue;
                }
                let Some(pe) = close(&b, p) else { continue };
                if squeeze(&b[p..pe]) != "(0)" {
                    continue;
                }
                let s = skip_ws(&b, pe);
                if s >= b.len() || b[s] != ';' {
                    continue;
                }
                let inner: Vec<char> = t[o + 1..e - 1].to_vec();
                let inner = trim_lines(&inner);
                let start = line_start(&t, i);
                let end = line_end(&t, s + 1);
                let indent: Vec<char> = t[start..i].to_vec();
                let mut rep = vec![];
                for line in inner.split(|&c| c == '\n') {
                    let l: Vec<char> = line.iter().copied().skip_while(|c| c.is_whitespace()).collect();
                    if !l.is_empty() {
                        rep.extend(&indent);
                        rep.extend(l);
                        rep.push('\n');
                    }
                }
                t = [&t[..start], &rep[..], &t[end..]].concat();
                changed = true;
                continue 'again;
            }
            if keyword_at(&b, i, "while") && !is_do_tail(&b, i) {
                let p = skip_ws(&b, i + 5);
                if p >= b.len() || b[p] != '(' {
                    continue;
                }
                let Some(pe) = close(&b, p) else { continue };
                if squeeze(&b[p..pe]) != "(0)" {
                    continue;
                }
                let s = skip_ws(&b, pe);
                let end = if s < b.len() && b[s] == ';' {
                    s + 1
                } else if s < b.len() && b[s] == '{' {
                    let Some(e) = close(&b, s) else { continue };
                    if b[s + 1..e - 1].iter().any(|&c| !c.is_whitespace() && c != ';') {
                        continue;
                    }
                    e
                } else {
                    continue;
                };
                let start = line_start(&t, i);
                let end = line_end(&t, end);
                t = [&t[..start], &t[end..]].concat();
                changed = true;
                continue 'again;
            }
        }
        break;
    }
    (t, changed)
}

/// Whether the `while` at `i` ends a `do { } while (...)`.
fn is_do_tail(b: &[char], i: usize) -> bool {
    let p = skip_ws_back(b, i);
    if p == 0 || b[p - 1] != '}' {
        return false;
    }
    let mut depth = 0i64;
    for j in (0..p).rev() {
        match b[j] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    let k = skip_ws_back(b, j);
                    return k >= 2 && keyword_at(b, k - 2, "do");
                }
            }
            _ => {}
        }
    }
    false
}

fn trim_lines(t: &[char]) -> Vec<char> {
    let s: String = t.iter().collect();
    s.trim_matches(|c: char| c == '\n' || c == '\r' || c == ' ' || c == '\t').chars().collect()
}

/// Start of the line holding `i` when only spaces precede it there, else `i`.
fn line_start(t: &[char], i: usize) -> usize {
    let mut j = i;
    while j > 0 && (t[j - 1] == ' ' || t[j - 1] == '\t') {
        j -= 1;
    }
    if j == 0 || t[j - 1] == '\n' { j } else { i }
}

/// Past the newline that ends the line at `i` when only spaces follow, else `i`.
fn line_end(t: &[char], i: usize) -> usize {
    let mut j = i;
    while j < t.len() && (t[j] == ' ' || t[j] == '\t' || t[j] == '\r') {
        j += 1;
    }
    if j < t.len() && t[j] == '\n' { j + 1 } else if j == t.len() { j } else { i }
}

fn replace_word(t: &[char], from: &str, to: &str) -> Vec<char> {
    let hits = words(t, from);
    let mut out = vec![];
    let mut last = 0;
    for h in hits {
        out.extend(&t[last..h]);
        out.extend(to.chars());
        last = h + from.chars().count();
    }
    out.extend(&t[last..]);
    out
}

struct Found {
    guard: usize,
    stop: usize,
    zero: (usize, usize),
    bound: String,
    counter: String,
    kind: &'static str,
    mask: u64,
    decls: Vec<String>,
    key: Option<String>,
    body: Vec<char>,
}

fn match_at(f: &[char], b: &[char], do_at: usize) -> Option<Found> {
    let o = skip_ws(b, do_at + 2);
    if o >= b.len() || b[o] != '{' {
        return None;
    }
    let e = close(b, o)?;
    let w = skip_ws(b, e);
    if !keyword_at(b, w, "while") {
        return None;
    }
    let p = skip_ws(b, w + 5);
    if p >= b.len() || b[p] != '(' {
        return None;
    }
    let pe = close(b, p)?;
    let semi = skip_ws(b, pe);
    if semi >= b.len() || b[semi] != ';' {
        return None;
    }
    let (counter, mask, key) = masked_test(&b[p + 1..pe - 1])?;
    let kind = match mask {
        0xFF => "u8",
        0xFFFF => "u16",
        _ => return None,
    };
    // the guard block: `{ decls; [K = B;] do ... ; }`
    let block_end = skip_ws(b, semi + 1);
    if block_end >= b.len() || b[block_end] != '}' {
        return None;
    }
    let mut depth = 0i64;
    let mut open = None;
    for i in (0..do_at).rev() {
        match b[i] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                open = Some(i);
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let open = open?;
    if close(b, open)? != block_end + 1 {
        return None;
    }
    let head = skip_ws_back(b, open);
    if head == 0 || b[head - 1] != ')' {
        return None;
    }
    let mut d = 0i64;
    let mut cp = None;
    for i in (0..head).rev() {
        match b[i] {
            ')' => d += 1,
            '(' => {
                d -= 1;
                if d == 0 {
                    cp = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let cp = cp?;
    let kw = skip_ws_back(b, cp);
    if kw < 2 || !keyword_at(b, kw - 2, "if") {
        return None;
    }
    let guard = kw - 2;
    let bound = guard_bound(&b[cp + 1..head - 1])?;
    // statements between `{` and `do`
    let pre: String = b[open + 1..do_at].iter().collect();
    let mut decls = vec![];
    let mut key_copy = false;
    for stmt in pre.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        let (lhs, rhs) = stmt.split_once('=')?;
        let (lhs, rhs) = (lhs.trim(), rhs.trim());
        let parts: Vec<&str> = lhs.split_whitespace().collect();
        if parts.len() == 1 && parts[0] == key && rhs == bound && !key_copy {
            key_copy = true;
        } else if parts.len() >= 2
            && parts.iter().all(|p| is_ident(p))
            && !key_copy
            && (parse_mask(rhs).is_some() || rhs.strip_prefix('-').and_then(parse_mask).is_some())
        {
            decls.push(format!("{stmt};"));
        } else {
            return None;
        }
    }
    if !key_copy && key != bound {
        return None;
    }
    if counter == bound || counter == key {
        return None;
    }
    // the body: one step, every other read masked, nothing read after the step
    let inside = &b[o + 1..e - 1];
    if !words(inside, "continue").is_empty() || !words(inside, "goto").is_empty() || !words(inside, "break").is_empty() {
        return None;
    }
    let hits = words(inside, &counter);
    let mut step = None;
    for &h in &hits {
        let after = skip_ws(inside, h + counter.chars().count());
        let rest: String = inside[after..inside.len().min(after + 24)].iter().collect();
        let rest_sq: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
        let is_step = rest_sq.starts_with("+=1;") || rest_sq.starts_with("++;") || rest_sq.starts_with(&format!("={counter}+1;"));
        if is_step {
            if step.is_some() {
                return None;
            }
            let semi = (after..inside.len()).find(|&i| inside[i] == ';')?;
            let before = skip_ws_back(inside, h);
            if before > 0 && !matches!(inside[before - 1], ';' | '{' | '}') {
                return None;
            }
            step = Some((h, semi + 1));
        } else {
            let before = skip_ws_back(inside, h);
            if before == 0 || inside[before - 1] != '(' || after >= inside.len() || inside[after] != '&' {
                return None;
            }
            let m = skip_ws(inside, after + 1);
            let me = (m..inside.len()).find(|&i| !is_word(inside[i]))?;
            let lit: String = inside[m..me].iter().collect();
            if parse_mask(&lit) != Some(mask) || inside[skip_ws(inside, me)] != ')' {
                return None;
            }
            if step.is_some() {
                return None;
            }
        }
    }
    let step = step?;
    // the counter's zero before the guard, unread in between
    let zeros: Vec<usize> = words(&b[..guard], &counter)
        .into_iter()
        .filter(|&h| {
            let a = skip_ws(b, h + counter.chars().count());
            let rest: String = b[a..b.len().min(a + 8)].iter().filter(|c| !c.is_whitespace()).collect();
            rest.starts_with("=0;")
        })
        .collect();
    let zero_at = *zeros.last()?;
    if words(&b[zero_at + 1..guard], &counter).len() > 0 {
        return None;
    }
    let zero_semi = (zero_at..guard).find(|&i| b[i] == ';')?;
    let mut body: Vec<char> = f[o + 1..e - 1].to_vec();
    let (s0, s1) = (o + 1 + step.0, o + 1 + step.1);
    let (s0, s1) = (line_start(f, s0) - (o + 1), line_end(f, s1) - (o + 1));
    body = [&body[..s0], &body[s1..]].concat();
    Some(Found {
        guard,
        stop: block_end + 1,
        zero: (line_start(f, zero_at), line_end(f, zero_semi + 1)),
        bound,
        counter,
        kind,
        mask,
        decls,
        key: key_copy.then_some(key),
        body,
    })
}

fn build(f: &[char], m: &Found, hoist: bool, fresh: &str) -> Vec<char> {
    let (body, _) = open_fences(&m.body);
    let body = replace_word(&body, &m.counter, fresh);
    let indent: String = {
        let ls = line_start(f, m.guard);
        if ls < m.guard { f[ls..m.guard].iter().collect() } else { "    ".into() }
    };
    let mut lp = String::from("{\n");
    if !hoist {
        for d in &m.decls {
            lp.push_str(&format!("{indent}  {d}\n"));
        }
    }
    lp.push_str(&format!("{indent}  for ({fresh} = 0; {fresh} < {}; {fresh}++)\n{indent}  {{", m.bound));
    let b: String = body.iter().collect();
    lp.push_str(b.trim_end());
    lp.push_str(&format!("\n{indent}  }}\n{indent}}}"));
    let lp: Vec<char> = lp.chars().collect();
    let mut t: Vec<char> = [&f[..m.zero.0], &f[m.zero.1..m.guard], &lp[..], &f[m.stop..]].concat();
    // the copied bound's declaration, when nothing else reads it
    if let Some(k) = &m.key {
        let bt = blank(&t);
        let hits = words(&bt, k);
        if hits.len() == 1 {
            let h = hits[0];
            let ls = t[..h].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let semi = (h..bt.len()).find(|&i| bt[i] == ';');
            let decl_ok = semi.is_some_and(|s| bt[h..s].iter().all(|c| c.is_whitespace() || is_word(*c)))
                && bt[ls..h].iter().all(|c| c.is_whitespace() || is_word(*c))
                && ls < h;
            if let (true, Some(s)) = (decl_ok, semi) {
                let le = line_end(&t, s + 1);
                t = [&t[..ls], &t[le..]].concat();
            }
        }
    }
    let bt = blank(&t);
    let Some(brace) = bt.iter().position(|&c| c == '{') else { return t };
    let mut top = format!("\n  {} {fresh};", m.kind);
    if hoist {
        for d in &m.decls {
            top.push_str(&format!("\n  {d}"));
        }
    }
    let top: Vec<char> = top.chars().collect();
    let at = line_end(&t, brace + 1);
    let at = if at > brace + 1 && t[at - 1] == '\n' { at - 1 } else { brace + 1 };
    [&t[..at], &top[..], &t[at..]].concat()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let f = &source[s..e];
    let b = blank(f);
    let fresh = ["i", "i2", "count", "n_i"].into_iter().find(|n| words(&b, n).is_empty());
    let Some(fresh) = fresh else { return vec![] };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..b.len() {
        if !keyword_at(&b, i, "do") {
            continue;
        }
        let Some(m) = match_at(f, &b, i) else { continue };
        let _ = m.mask;
        for hoist in [true, false] {
            if !hoist && m.decls.is_empty() {
                continue;
            }
            let t = build(f, &m, hoist, fresh);
            let text: Vec<char> = [&source[..s], &t[..], &source[e..]].concat();
            if text != source && !out.iter().any(|(_, x)| x == &text) {
                out.push((cs(FAMILY), text));
            }
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_bound_copy_narrow_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = "\
void func_80001000(s32 arg0, u8 arg1, u8 arg3)
{
  s32 key;
  s16 var_14 = 0x14;
  s32 var_a1;
  void *temp_a0;
  void *temp_v1_29;
  var_a1 = arg0;
  draw(0x20, 0x19, var_a1 & 0xFF);
  if (D_8009328E == 0)
  {
    var_a1 = 0;
    if (arg3 == 0)
    {
      rect(arg1 + 0x28);
    }
    else
      if (arg1 != 0)
    {
      s16 var_19 = 0x19;
      key = arg1;
      do
      {
        temp_a0 = gfxCursor[0];
        gfxCursor[0] = temp_a0 + 8;
        {
          s32 arg0 = (var_a1 & 0xFF) * 4;
          do
          {
            *((s32 *) (((char *) temp_a0) + 4)) = (var_14 << 14) | ((var_19 + ((short) (arg0 + 0xF))) * 4);
          }
          while (0);
        }
        while (0)
        {
          ;
        }

        temp_v1_29 = gfxCursor[0];
        gfxCursor[0] = temp_v1_29 + 8;
        *((s32 *) (((char *) temp_v1_29) + 0)) = 0xB3000000;
        var_a1 += 1;
        *((s32 *) (((char *) temp_v1_29) + 4)) = 0x04000400;
      }
      while (((u32) (var_a1 & 0xFF)) < key);
    }
  }
  done();
}
";

    #[test]
    fn writes_the_narrow_for_loop_with_fences_opened_and_constants_at_entry() {
        let src = cs(BEFORE);
        let out = variants(&src, &cs("func_80001000"));
        assert_eq!(out.len(), 2, "{out:?}");
        let first: String = out[0].1.iter().collect();
        assert_eq!(out[0].0, cs(FAMILY));
        assert!(first.starts_with("void func_80001000(s32 arg0, u8 arg1, u8 arg3)\n{\n  u8 i;\n  s16 var_19 = 0x19;\n  s16 var_14"), "{first}");
        assert!(first.contains("for (i = 0; i < arg1; i++)"), "{first}");
        assert!(first.contains("s32 arg0 = (i & 0xFF) * 4;"));
        assert!(!first.contains("while (0)"), "{first}");
        assert!(!first.contains("do\n"), "{first}");
        assert!(!first.contains("var_a1 = 0;"));
        assert!(!first.contains("var_a1 += 1"));
        assert!(!first.contains("key"), "{first}");
        assert!(first.contains("draw(0x20, 0x19, var_a1 & 0xFF);"));
        assert!(first.contains("= (var_14 << 14) | ((var_19 + ((short) (arg0 + 0xF))) * 4);"));
        assert!(first.contains("= 0x04000400;"));
        assert_eq!(first.matches('{').count(), first.matches('}').count());
        let second: String = out[1].1.iter().collect();
        assert!(second.contains("s16 var_19 = 0x19;\n        for (i = 0;"), "{second}");
    }

    #[test]
    fn leaves_a_counter_read_after_its_step() {
        let src = cs(&BEFORE.replace(
            "        var_a1 += 1;\n        *((s32 *) (((char *) temp_v1_29) + 4)) = 0x04000400;",
            "        var_a1 += 1;\n        *((s32 *) (((char *) temp_v1_29) + 4)) = (var_a1 & 0xFF);",
        ));
        assert!(variants(&src, &cs("func_80001000")).is_empty());
    }

    #[test]
    fn leaves_an_unmasked_counter_read() {
        let src = cs(&BEFORE.replace("s32 arg0 = (var_a1 & 0xFF) * 4;", "s32 arg0 = var_a1 * 4;"));
        assert!(variants(&src, &cs("func_80001000")).is_empty());
    }
}
