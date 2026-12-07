//! loop_symbol_offset_base: a global's address with a constant offset used inside a loop (`f(&D_800B2814 - 0x14)`,
//! `(u8 *)&gObj + 8`), written through a pointer local set before the loop (`base = &D_800B2814;` then
//! `f(base - 0x14)`).
//!
//! Written inline, the expander folds the offset into the symbol (`(const (plus SYM -20))`), so every use is one
//! `lui; addiu %lo(SYM-0x14)` pair. The target instead builds the symbol itself and subtracts afterwards
//! (`lui $t0, %hi(SYM); addiu $t0, $t0, %lo(SYM); jal f; addiu $a0, $t0, -0x14`): the address is a pseudo of its
//! own, loop.c hoists it out of the loop, global.c gives it no register (a loop full of calls has no saved register
//! left for it), and reload rematerialises its REG_EQUIV constant into a spill register (`$t0`, `$a3`) at the use,
//! where the offset stays a separate `addiu`. A pointer local set before the loop is that pseudo.
//! SN64 GCC 2.7.2 `-O1 -g` (0001 cc1, 0004 assembler), a 479-instruction N64 camera framing routine: the inline
//! `loadTransformMatrix(&D_800B2814 - 0x14)` scored 615 and the pointer local set just before the `do { } while`
//! matched it (0). Offered for each symbol with the local set just before the outermost and the innermost loop that
//! holds the expression, and as an initialised declaration at the top of the function; when several symbols qualify,
//! all of them together as one more child.

use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_symbol_offset_base";
const LIMIT: usize = 10;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 173,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const BYTE_TYPES: &[&str] = &["u8", "s8", "char"];
const SIMPLE_TYPES: &[&str] = &["u8", "s8", "char", "s16", "u16", "s32", "u32", "int", "short", "f32", "f64"];

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index just past the bracket matching `b[at]` (`(`/`{`), skipping string and char literals.
fn close(b: &[u8], at: usize) -> Option<usize> {
    let (open, shut) = match b[at] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0i32;
    let mut i = at;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
        } else if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += 1;
    }
    None
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn back_ws(b: &[u8], mut i: usize) -> usize {
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

fn word_at(b: &[u8], at: usize, w: &str) -> bool {
    let wb = w.as_bytes();
    b.len() >= at + wb.len()
        && &b[at..at + wb.len()] == wb
        && (at == 0 || !ok(b[at - 1]))
        && !b.get(at + wb.len()).is_some_and(|&c| ok(c))
}

/// The end of an integer literal starting at `at` (`0x14`, `20`, `0x14U`), if there is one.
fn literal_end(b: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    if b.get(i) == Some(&b'0') && matches!(b.get(i + 1), Some(b'x' | b'X')) {
        i += 2;
        let s = i;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        if i == s {
            return None;
        }
    } else {
        let s = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == s {
            return None;
        }
    }
    while i < b.len() && matches!(b[i], b'u' | b'U') {
        i += 1;
    }
    if b.get(i).is_some_and(|&c| ok(c) || c == b'.') {
        return None;
    }
    Some(i)
}

/// The loops of `b[from..to]`: (statement start, body `{`, body end just past `}`).
fn loops(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if word_at(b, i, "do") {
            let open = skip_ws(b, i + 2);
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open) {
                    if word_at(b, skip_ws(b, end), "while") {
                        out.push((i, open, end));
                    }
                }
            }
        } else if word_at(b, i, "while") || word_at(b, i, "for") {
            let p = skip_ws(b, i + if b[i] == b'w' { 5 } else { 3 });
            // a `while` that ends a `do` loop is not a loop head
            let before = b[from..i].iter().rposition(|c| !c.is_ascii_whitespace()).map(|x| b[from + x]);
            if b.get(p) == Some(&b'(') && before != Some(b'}') {
                if let Some(q) = close(b, p) {
                    let open = skip_ws(b, q);
                    if b.get(open) == Some(&b'{') {
                        if let Some(end) = close(b, open) {
                            out.push((i, open, end));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    out
}

/// One `&SYM ± K` (or `(T *)&SYM ± K` with a byte type `T`) in the body.
struct Use {
    /// Start of the replaced text (the `&`, or the cast's `(`) and the end of the symbol.
    start: usize,
    sym_end: usize,
    sym: String,
    /// The pointer type the local takes (`u8`), and how it is set (`&SYM` or `(u8 *)&SYM`).
    ty: String,
    init: String,
}

/// The `extern T SYM;` (or `T SYM;`) declaration's type, when it is one simple word.
fn declared_type(text: &str, sym: &str) -> Option<String> {
    for line in text.lines() {
        let l = line.trim().trim_start_matches("extern ").trim();
        let Some(rest) = l.strip_suffix(';') else { continue };
        let mut parts = rest.split_whitespace();
        let (Some(ty), Some(name), None) = (parts.next(), parts.next(), parts.next()) else { continue };
        if name == sym && SIMPLE_TYPES.contains(&ty) {
            return Some(ty.to_string());
        }
    }
    None
}

fn uses(text: &str, from: usize, to: usize) -> Vec<Use> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = from;
    while i < to {
        if b[i] != b'&' || b.get(i + 1) == Some(&b'&') || (i > 0 && b[i - 1] == b'&') {
            i += 1;
            continue;
        }
        // the symbol
        let s = skip_ws(b, i + 1);
        let mut e = s;
        while e < to && ok(b[e]) {
            e += 1;
        }
        if e == s || b[s].is_ascii_digit() {
            i += 1;
            continue;
        }
        // a member, element or call of the symbol is not the symbol's address
        let after = skip_ws(b, e);
        if matches!(b.get(after), Some(b'[' | b'.' | b'(')) || b[after..].starts_with(b"->") {
            i = e;
            continue;
        }
        // `± K`
        if !matches!(b.get(after), Some(b'-' | b'+')) || matches!(b.get(after + 1), Some(b'-' | b'+' | b'=' | b'>')) {
            i = e;
            continue;
        }
        let k = skip_ws(b, after + 1);
        if literal_end(b, k).is_none() {
            i = e;
            continue;
        }
        let sym = text[s..e].to_string();
        // a cast to a byte pointer right before the `&`
        let p = back_ws(b, i);
        let mut cast: Option<(usize, String)> = None;
        if p > 0 && b[p - 1] == b')' {
            let star = back_ws(b, p - 1);
            if star > 0 && b[star - 1] == b'*' {
                let te = back_ws(b, star - 1);
                let mut ts = te;
                while ts > 0 && ok(b[ts - 1]) {
                    ts -= 1;
                }
                let tw = &text[ts..te];
                let open = back_ws(b, ts);
                if BYTE_TYPES.contains(&tw) && open > 0 && b[open - 1] == b'(' {
                    cast = Some((open - 1, tw.to_string()));
                }
            }
        }
        let (start, ty, init) = match cast {
            Some((at, tw)) => (at, tw.clone(), format!("({tw} *)&{sym}")),
            None => {
                // the `&` is unary: nothing that ends an operand right before it
                if p > 0 && (ok(b[p - 1]) || matches!(b[p - 1], b')' | b']')) {
                    i = e;
                    continue;
                }
                let Some(ty) = declared_type(text, &sym) else {
                    i = e;
                    continue;
                };
                (i, ty, format!("&{sym}"))
            }
        };
        out.push(Use { start, sym_end: e, sym, ty, init });
        i = e;
    }
    out
}

fn fresh(text: &str, taken: &[String]) -> String {
    let mut n = 0;
    loop {
        let name = if n == 0 { "symBase".to_string() } else { format!("symBase{n}") };
        if !text.contains(&name) && !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

fn indent_of(text: &str, at: usize) -> String {
    let a = text[..at].rfind('\n').map_or(0, |p| p + 1);
    text[a..].chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// One symbol's rewrite: which uses, the local's name and type, how it is set, and where (`None`: initialised at the
/// top of the function).
struct Plan<'a> {
    uses: Vec<&'a Use>,
    name: String,
    at: Option<usize>,
}

fn apply(text: &str, open: usize, plans: &[Plan]) -> String {
    // edits as (position, removed length, inserted text), applied from the end
    let mut edits: Vec<(usize, usize, String)> = vec![];
    let ind = indent_of(text, skip_ws(text.as_bytes(), open + 1));
    let ind = if ind.is_empty() { "    ".to_string() } else { ind };
    let mut decls = String::new();
    for p in plans {
        let u0 = p.uses[0];
        match p.at {
            Some(at) => {
                decls.push_str(&format!("\n{ind}{} *{};", u0.ty, p.name));
                let li = indent_of(text, at);
                edits.push((at, 0, format!("{} = {};\n{li}", p.name, u0.init)));
            }
            None => decls.push_str(&format!("\n{ind}{} *{} = {};", u0.ty, p.name, u0.init)),
        }
        for u in &p.uses {
            edits.push((u.start, u.sym_end - u.start, p.name.clone()));
        }
    }
    edits.push((open + 1, 0, decls));
    edits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let mut t = text.to_string();
    for (at, len, ins) in edits {
        t.replace_range(at..at + len, &ins);
    }
    t
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !text.is_ascii() {
        return out;
    }
    let b = text.as_bytes();
    let Some(head) = text.find(&format!("{name}(")) else { return out };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return out };
    let Some(end) = close(b, open) else { return out };
    let lps = loops(b, open, end);
    let all = uses(&text, open, end);
    let in_loop = |at: usize| lps.iter().filter(|l| l.1 < at && at < l.2).cloned().collect::<Vec<_>>();
    // per symbol (and pointer type): its uses inside loops, the outermost and innermost loop of the first one
    let mut keys: Vec<(String, String)> = vec![];
    for u in &all {
        let k = (u.sym.clone(), u.init.clone());
        if !in_loop(u.start).is_empty() && !keys.contains(&k) {
            keys.push(k);
        }
    }
    let mut taken: Vec<String> = vec![];
    let mut combined: Vec<Plan> = vec![];
    let mut children: Vec<String> = vec![];
    for (sym, init) in &keys {
        let first = all.iter().find(|u| &u.sym == sym && &u.init == init && !in_loop(u.start).is_empty()).unwrap();
        let around = in_loop(first.start);
        let outer = around.iter().min_by_key(|l| l.0).unwrap();
        let inner = around.iter().max_by_key(|l| l.0).unwrap();
        let local = fresh(&text, &taken);
        taken.push(local.clone());
        let mut spots: Vec<Option<usize>> = vec![Some(outer.0)];
        if inner.0 != outer.0 {
            spots.push(Some(inner.0));
        }
        spots.push(None);
        for (n, at) in spots.into_iter().enumerate() {
            let (lo, hi) = match at {
                Some(s) => {
                    let l = around.iter().find(|l| l.0 == s).unwrap();
                    (l.1, l.2)
                }
                None => (open, end),
            };
            let chosen: Vec<&Use> =
                all.iter().filter(|u| &u.sym == sym && &u.init == init && lo < u.start && u.start < hi).collect();
            if n == 0 {
                combined.push(Plan { uses: chosen.clone(), name: local.clone(), at });
            }
            children.push(apply(&text, open, &[Plan { uses: chosen, name: local.clone(), at }]));
        }
    }
    if combined.len() > 1 {
        children.push(apply(&text, open, &combined));
    }
    for c in children {
        let item = (cs(FAMILY), cs(&c));
        if c != text && !out.contains(&item) {
            out.push(item);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_symbol_offset_base.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "extern u8 D_800B2814;\nvoid f(s32 n) {\n    s32 i;\n    if (n != 0) {\n        do {\n            g();\n            load((s32 *)(&D_800B2814 - 0x14));\n            i++;\n        } while (i < n);\n    }\n}\n";

    #[test]
    fn sets_a_pointer_local_before_the_loop() {
        let out = run(SRC);
        let want = "extern u8 D_800B2814;\nvoid f(s32 n) {\n    u8 *symBase;\n    s32 i;\n    if (n != 0) {\n        symBase = &D_800B2814;\n        do {\n            g();\n            load((s32 *)(symBase - 0x14));\n            i++;\n        } while (i < n);\n    }\n}\n";
        assert!(out.iter().any(|c| c == want), "{out:#?}");
        let top = "void f(s32 n) {\n    u8 *symBase = &D_800B2814;\n    s32 i;";
        assert!(out.iter().any(|c| c.contains(top) && c.contains("load((s32 *)(symBase - 0x14));")), "{out:#?}");
    }

    #[test]
    fn byte_casts_and_several_symbols() {
        let src = "void f(void) {\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        a((u8 *)&gA + 8);\n        b((s8 *)&gB - 4, i);\n    }\n}\n";
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("    u8 *symBase;\n") && c.contains("symBase = (u8 *)&gA;\n    for")
            && c.contains("a(symBase + 8);") && c.contains("b((s8 *)&gB - 4, i);")), "{out:#?}");
        assert!(out.iter().any(|c| c.contains("a(symBase + 8);") && c.contains("b(symBase1 - 4, i);")
            && c.contains("s8 *symBase1;")), "{out:#?}");
    }

    #[test]
    fn needs_a_loop_a_unary_address_and_a_known_type() {
        // outside a loop
        assert!(run("extern u8 X;\nvoid f(void) {\n    g(&X - 4);\n}\n").is_empty());
        // a bitwise and, an element address, an unknown type
        assert!(run("extern u8 X;\nvoid f(s32 a) {\n    while (a) {\n        a = a & X - 4;\n    }\n}\n").is_empty());
        assert!(run("extern u8 X[];\nvoid f(s32 a) {\n    while (a) {\n        g(&X[2] - 4);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 a) {\n    while (a) {\n        g(&Y - 4);\n    }\n}\n").is_empty());
    }
}
