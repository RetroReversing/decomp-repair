//! Rust-only repair: a goto loop that walks a byte cursor beside a counter, written back as a `do`/`while` that
//! recomputes the cursor from the counter at the top of each turn.
//!
//! In an N64 game built with SN GCC 2.8.1 `-O2` (`-mfp64`), a 47-instruction function copied a 0x38-byte record
//! into a frame array (a 16-byte `movstrsi` loop plus a two-word rest), then for each of its three 16-byte rows
//! stored three `>> 3` bytes, a zero and 100, and passed the array on. m2c and a search had left the second loop as
//! a goto loop with the counter bumped first, a cursor `p = sp10; ... p += 0x10;` walk and the constant written as a
//! literal store; the rest as two word temporaries (500). No single step moves it:
//! - a goto loop stops loop.c (it never sees a loop), so the cursor stays a walk; with a real `do`/`while` and the
//!   cursor written as `p = sp10 + i * 0x10;` at the top, loop.c's strength reduction gives the target's one
//!   `addiu $a0, $a0, 0x10` in the delay slot (alone: 1245, 595 with the loop);
//! - the 100 the target keeps in `$a2` across the loop is a local set before it (a literal: 250);
//! - the counter's increment after the stores, and the stores in offset order (the target's 8, 9, 10, 0x10, 0x11;
//!   in the saved order 60, with 9 and 10 swapped 40);
//! - the two-word rest as one struct assignment (two word temporaries give other registers: 450).
//! All together 500 -> 0, so the family offers that combination as one child, then the combination without the
//! struct rest and without the reorder for functions that need only part of it.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_cursor_counter_rebase",
    families: &["goto_cursor_counter_rebase"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_cursor_counter_rebase";
const KEPT: &str = "kept_value";

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(is_ident_char)
}

fn parse_num(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A statement with its search fences (`do { X } while (0);`, `{ X }`, `/*...*/` comments) taken off.
fn unfence(line: &str) -> String {
    let mut s = line.trim().to_string();
    loop {
        let before = s.clone();
        while s.starts_with("/*") {
            match s.find("*/") {
                Some(e) => s = s[e + 2..].trim().to_string(),
                None => break,
            }
        }
        let q = squash(&s);
        if q.starts_with("do{") && q.ends_with("}while(0);") {
            let open = s.find('{').unwrap();
            let close = s.rfind('}').unwrap();
            s = s[open + 1..close].trim().to_string();
        } else if s.starts_with('{') && s.ends_with('}') {
            s = s[1..s.len() - 1].trim().to_string();
        }
        if s == before {
            return s;
        }
    }
}

/// `V += 1;` / `V++;` / `V = V + 1;`: the variable.
fn increment_of(stmt: &str) -> Option<String> {
    let q = squash(stmt);
    for suf in ["+=1;", "++;"] {
        if let Some(v) = q.strip_suffix(suf) {
            if is_ident(v) {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// `V += N;`: the variable and the step.
fn advance_of(stmt: &str) -> Option<(String, i64)> {
    let q = squash(stmt);
    let (v, n) = q.strip_suffix(';')?.split_once("+=")?;
    let n = parse_num(n)?;
    (is_ident(v) && n > 1).then(|| (v.to_string(), n))
}

/// `V = X;`: the variable and the value (an identifier).
fn plain_assign(stmt: &str) -> Option<(String, String)> {
    let q = squash(stmt);
    let (v, x) = q.strip_suffix(';')?.split_once('=')?;
    (is_ident(v) && is_ident(x)).then(|| (v.to_string(), x.to_string()))
}

/// The byte offset a store through `p` writes: the left side names `p+K` or `p[K]`.
fn store_offset(stmt: &str, p: &str) -> Option<i64> {
    let q = squash(stmt);
    let eq = q.find('=')?;
    if q[eq + 1..].starts_with('=') {
        return None;
    }
    let lhs = &q[..eq];
    for pat in [format!("{p})+"), format!("{p}+")] {
        if let Some(i) = lhs.find(&pat) {
            let tail = &lhs[i + pat.len()..];
            let n: String = tail.chars().take_while(|c| is_ident_char(*c)).collect();
            return parse_num(&n);
        }
    }
    if let Some(i) = lhs.find(&format!("{p}[")) {
        let tail = &lhs[i + p.len() + 1..];
        let n: String = tail.chars().take_while(|c| is_ident_char(*c)).collect();
        return parse_num(&n);
    }
    None
}

/// The statement's right side when it is a nonzero integer literal (a stored constant), with its byte position.
fn constant_rhs(stmt: &str) -> Option<(usize, usize, i64)> {
    let semi = stmt.rfind(';')?;
    let eq = stmt[..semi].rfind('=')?;
    let rhs = stmt[eq + 1..semi].trim();
    let n = parse_num(rhs)?;
    (n != 0 && !stmt[..eq].ends_with(['=', '!', '<', '>'])).then(|| (eq + 1, semi, n))
}

fn word_read_of(q: &str) -> Option<(String, i64)> {
    // `*(s32*)((s8*)Q+K)` with any parenthesisation, squashed.
    let i = q.find("(s8*)")?;
    let rest = &q[i + 5..];
    let rest = rest.trim_start_matches('(');
    let base: String = rest.chars().take_while(|c| is_ident_char(*c)).collect();
    let after = rest[base.len()..].trim_start_matches(')');
    let after = after.strip_prefix('+')?;
    let k: String = after.chars().take_while(|c| is_ident_char(*c)).collect();
    (q.contains("s32*") && is_ident(&base)).then(|| (base, parse_num(&k).unwrap_or(-1)))
}

/// Four statements `A = word 0 of Q; B = word 4 of Q; word 0 of R = A; word 4 of R = B;` as one struct copy.
fn pair_copy(stmts: &[String]) -> Option<String> {
    if stmts.len() != 4 {
        return None;
    }
    let q: Vec<String> = stmts.iter().map(|s| squash(&unfence(s))).collect();
    let (a, ra) = q[0].strip_suffix(';')?.split_once('=')?;
    let (b, rb) = q[1].strip_suffix(';')?.split_once('=')?;
    let (la, va) = q[2].strip_suffix(';')?.rsplit_once('=')?;
    let (lb, vb) = q[3].strip_suffix(';')?.rsplit_once('=')?;
    if !is_ident(a) || !is_ident(b) || va != a || vb != b {
        return None;
    }
    let (src0, k0) = word_read_of(ra)?;
    let (src1, k1) = word_read_of(rb)?;
    let (dst0, d0) = word_read_of(la)?;
    let (dst1, d1) = word_read_of(lb)?;
    (src0 == src1 && dst0 == dst1 && k0 == 0 && k1 == 4 && d0 == 0 && d1 == 4).then(|| {
        format!("*(__repair_words2 *){dst0} = *(__repair_words2 *){src0};")
    })
}

struct Loop {
    /// Line index of the loop's head (`L: {` or `do {`) and of its closing line.
    head: usize,
    close: usize,
    counter: String,
    bound: String,
}

fn find_loop(lines: &[String]) -> Option<Loop> {
    for (h, line) in lines.iter().enumerate() {
        let q = squash(line);
        let label = q.strip_suffix(":{").filter(|l| is_ident(l));
        let is_do = q == "do{";
        if label.is_none() && !is_do {
            continue;
        }
        // The closing line at the same depth.
        let mut depth = 0i32;
        for (c, l) in lines.iter().enumerate().skip(h) {
            for ch in l.chars() {
                match ch {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth == 0 && c > h {
                    break;
                }
            }
            if depth > 0 || c == h {
                continue;
            }
            let cq = squash(l);
            let cond = if let Some(label) = label {
                cq.strip_prefix("}if(").and_then(|r| r.strip_suffix(&format!("){{goto{label};}}")))
            } else {
                cq.strip_prefix("}while(").and_then(|r| r.strip_suffix(");"))
            };
            let Some(cond) = cond else { break };
            let Some((counter, bound)) = cond.split_once('<') else { break };
            if is_ident(counter) && !bound.starts_with('=') && !bound.is_empty() {
                return Some(Loop { head: h, close: c, counter: counter.into(), bound: bound.into() });
            }
            break;
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (tail, sort) in [(true, true), (false, true), (true, false), (false, false)] {
        if let Some(t) = rewrite(&src, &name, tail, sort) {
            let t = cs(&t);
            if t != source && !out.iter().any(|(_, x)| *x == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    out
}

fn rewrite(src: &str, name: &str, tail: bool, sort: bool) -> Option<String> {
    let lines: Vec<String> = src.lines().map(String::from).collect();
    // The function's body: from its signature line's `{` to the line with the matching `}`.
    let sig = lines.iter().position(|l| {
        l.contains(&format!("{name}(")) && !l.trim_end().ends_with(';') && !l.trim_start().starts_with("//")
    })?;
    let open = (sig..lines.len()).find(|&i| lines[i].contains('{'))?;
    let mut depth = 0i32;
    let mut end = None;
    for (i, l) in lines.iter().enumerate().skip(open) {
        depth += l.matches('{').count() as i32 - l.matches('}').count() as i32;
        if depth == 0 {
            end = Some(i);
            break;
        }
    }
    let end = end?;
    // A body opened and closed on one line (`void f(void) { }`) has no lines between: an error report showed the slice
    // below panic on one ("slice index starts at 2 but ends at 1").
    if end <= open {
        return None;
    }
    let body = &lines[open + 1..end];
    let lp = find_loop(body)?;
    let inner: Vec<String> = body[lp.head + 1..lp.close].iter().map(|l| unfence(l)).collect();
    if inner.iter().any(|s| s.contains('{') || s.contains("goto") || s.contains(':') && !s.contains("::")) {
        return None;
    }
    let inner: Vec<String> = inner.into_iter().filter(|s| !s.is_empty()).collect();
    let incs = inner.iter().filter(|s| increment_of(s).as_deref() == Some(&lp.counter)).count();
    let advs: Vec<(String, i64)> = inner.iter().filter_map(|s| advance_of(s)).collect();
    if incs != 1 || advs.len() != 1 {
        return None;
    }
    let (p, step) = advs[0].clone();
    if p == lp.counter {
        return None;
    }
    // The cursor's start: the closest `p = X;` above the loop, after the counter's own start.
    let start = (0..lp.head).rev().find(|&i| plain_assign(&unfence(&body[i])).is_some_and(|(v, _)| v == p))?;
    let (_, base) = plain_assign(&unfence(&body[start]))?;
    let counter_zero = (0..lp.head).rev().any(|i| {
        let q = squash(&unfence(&body[i]));
        q == format!("{}=0;", lp.counter)
    });
    if !counter_zero {
        return None;
    }
    // The cursor must not be read after the loop (it now stops one row short).
    if body[lp.close + 1..].iter().any(|l| {
        let q = squash(l);
        q.split(|c: char| !is_ident_char(c)).any(|w| w == p)
    }) {
        return None;
    }
    let mut stores: Vec<String> = inner
        .iter()
        .filter(|s| increment_of(s).as_deref() != Some(&lp.counter) && advance_of(s).map(|a| a.0) != Some(p.clone()))
        .cloned()
        .collect();
    if stores.is_empty() || stores.iter().any(|s| store_offset(s, &p).is_none()) {
        return None;
    }
    // One nonzero constant stored: kept in a local set before the loop.
    let consts: Vec<i64> = stores.iter().filter_map(|s| constant_rhs(s).map(|c| c.2)).collect();
    let kept = consts.first().copied().filter(|k| consts.iter().all(|c| c == k));
    if let Some(_) = kept {
        for s in stores.iter_mut() {
            if let Some((a, b, _)) = constant_rhs(s) {
                *s = format!("{} {KEPT}{}", &s[..a], &s[b..]);
            }
        }
    }
    if sort {
        stores.sort_by_key(|s| store_offset(s, &p).unwrap_or(0));
    }
    let ind = "    ";
    let mut new_body: Vec<String> = vec![];
    if kept.is_some() {
        if src.split(|c: char| !is_ident_char(c)).any(|w| w == KEPT) {
            return None;
        }
    }
    let mut i = 0;
    let mut decl_done = kept.is_none();
    while i < body.len() {
        if i == start {
            i += 1;
            continue;
        }
        // The kept constant's declaration goes after the last declaration line.
        if !decl_done {
            let q = body[i].trim();
            let is_decl = q.ends_with(';') && !q.contains('=') && q.split_whitespace().count() >= 2 && !q.starts_with("return");
            if !is_decl && !q.is_empty() {
                new_body.push(format!("{ind}s32 {KEPT};"));
                decl_done = true;
            }
        }
        if tail && i + 4 <= lp.head {
            if let Some(copy) = pair_copy(&body[i..i + 4]) {
                new_body.push(format!("{ind}{copy}"));
                i += 4;
                continue;
            }
        }
        if i == lp.head {
            if let Some(k) = kept {
                new_body.push(format!("{ind}{KEPT} = {k};"));
            }
            new_body.push(format!("{ind}do {{"));
            new_body.push(format!("{ind}{ind}{p} = {base} + {} * {step};", lp.counter));
            for s in &stores {
                new_body.push(format!("{ind}{ind}{}", s.trim()));
            }
            new_body.push(format!("{ind}{ind}{} += 1;", lp.counter));
            new_body.push(format!("{ind}}} while ({} < {});", lp.counter, lp.bound));
            i = lp.close + 1;
            continue;
        }
        new_body.push(body[i].clone());
        i += 1;
    }
    let mut out: Vec<String> = lines[..open + 1].to_vec();
    out.extend(new_body);
    out.extend(lines[end..].iter().cloned());
    let mut text = out.join("\n");
    if src.ends_with('\n') {
        text.push('\n');
    }
    if text.contains("__repair_words2") && !src.contains("__repair_words2;") {
        let at = text.lines().take(sig).map(|l| l.len() + 1).sum::<usize>();
        text.insert_str(at, "typedef struct { s32 w[2]; } __repair_words2;\n");
    }
    Some(text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_cursor_counter_rebase.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("goto_cursor_counter_rebase.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The saved best of the 47-instruction function (SN GCC 2.8.1), search scaffolding and all.
    const SRC: &str = "s32 func_80048B3C();

typedef struct { s32 w[4]; } __repair_words4;
void func_80042320(s32 arg0, s32 arg1) {
    u8 sp10[0x38];
    char *var_a0;
    char *var_a2;
    s32 temp_a3;
    s32 temp_v0;
    s32 var_a1;
    void *var_v1;
    s32 temp_copy;

    var_a2 = sp10;
    temp_v0 = (arg1 * 0x38) + arg0;
    var_v1 = temp_v0 + 0x48;
    do {
        (*(__repair_words4 *)((s8 *)var_a2 + 0x0)) = *(__repair_words4 *) ((s8 *) var_v1 + 0x0);
        /*__repair_loop_weight*/do { var_v1 += 0x10; } while (0);
        do { var_a2 += 0x10; } while (0);
    } while (var_v1 != (temp_v0 + 0x78));
    temp_a3 = (*(s32 *)((s8 *)var_v1 + 0));
    temp_copy = (s32) (*(s32 *)((s8 *)var_v1 + 4));
    (*(s32 *)((s8 *)var_a2 + 0)) = temp_a3;
    (*(s32 *)((s8 *)var_a2 + 4)) = temp_copy;
    do { var_a1 = 0; } while (0);
    var_a0 = sp10;
    loop_1: {
        do { var_a1 += 1; } while (0);
        (*(s8 *)((s8 *)var_a0 + 0x11)) = 0x64;
        (*(s8 *)((s8 *)var_a0 + 0x10)) = 0;
        (*(s8 *)((s8 *)var_a0 + 8)) = (s8) ((u8) (*(u8 *)((s8 *)var_a0 + 0xC)) >> 3);
        (*(s8 *)((s8 *)var_a0 + 0xA)) = (s8) ((u8) (*(u8 *)((s8 *)var_a0 + 0xE)) >> 3);
        (*(s8 *)((s8 *)var_a0 + 9)) = (s8) ((u8) (*(u8 *)((s8 *)var_a0 + 0xD)) >> 3);
        do { do { do { var_a0 += 0x10; } while (0); } while (0); } while (0);
    } if (var_a1 < 3) { goto loop_1; }
    func_80048B3C(sp10);
}
";

    #[test]
    fn rebases_the_cursor_keeps_the_constant_and_copies_the_rest() {
        let v = variants(&cs(SRC), &cs("func_80042320"));
        assert!(!v.is_empty());
        let first: String = v[0].1.iter().collect();
        let q = squash(&first);
        assert!(q.contains("typedefstruct{s32w[2];}__repair_words2;"), "{first}");
        assert!(q.contains("*(__repair_words2*)var_a2=*(__repair_words2*)var_v1;"), "{first}");
        assert!(q.contains("s32kept_value;"), "{first}");
        assert!(q.contains("kept_value=100;do{var_a0=sp10+var_a1*16;"), "{first}");
        // Offset order: 8, 9, 0xA, 0x10, then the kept constant at 0x11, the counter last.
        let at = |s: &str| q.find(&squash(s)).unwrap();
        assert!(at("var_a0 + 8)") < at("var_a0 + 9)"));
        assert!(at("var_a0 + 9)") < at("var_a0 + 0xA)"));
        assert!(at("var_a0 + 0xA)") < at("var_a0 + 0x10)"));
        assert!(q.contains("+0x11))=kept_value;var_a1+=1;}while(var_a1<3);"), "{first}");
        assert!(!q.contains("var_a0=sp10;"), "{first}");
        assert!(!q.contains("goto"), "{first}");
        assert!(!q.contains("var_a0+=0x10"), "{first}");
        assert!(v.len() >= 3);
    }

    #[test]
    fn leaves_a_cursor_read_after_the_loop() {
        let src = SRC.replace("func_80048B3C(sp10);", "func_80048B3C(var_a0);");
        assert!(variants(&cs(&src), &cs("func_80042320")).is_empty());
    }

    #[test]
    fn leaves_a_body_on_one_line() {
        assert!(variants(&cs("s32 f();\nvoid f(void) { }\n"), &cs("f")).is_empty());
        assert!(variants(&cs("void f(void) {}"), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_loop_with_no_cursor() {
        let src = SRC.replace("do { do { do { var_a0 += 0x10; } while (0); } while (0); } while (0);", "");
        assert!(variants(&cs(&src), &cs("func_80042320")).is_empty());
    }
}
