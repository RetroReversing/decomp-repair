//! A global array's address held in a `register` base local, and a temporary that is only stored to a global and
//! read back, written as that global: one combined child, because under IDO -O1 each edit alone scores worse.
//!
//! Case (an N64 IDO 5.3 `-O1` game, a 63-instruction setter that points twenty globals into one record): m2c wrote
//!
//! ```c
//! register u8 *temp;
//! temp = *(u8 **)(D_80110A00 + arg0 * 4 + 0xE12C);
//! D_8011F230 = temp;
//! D_8011FCB0 = D_80110A00 + 0x80;
//! D_8011F220 = temp + 8;          /* ... fifteen more `temp + k` */
//! ```
//!
//! The target keeps `&D_80110A00` in `$a1` (the register local the original had) and the loaded record pointer in a
//! temporary register `$t8`, never in a register local: the original stored the load straight into `D_8011F230` and
//! read `D_8011F230 + k` afterwards, and ugen (-O1) still has the stored register as that global's value, since the
//! stores in between go to other named globals (a hypothesis from the measured scores, not read in IDO's source).
//! Measured with the app's judge: 145; base local alone 180; global read back alone 450; both 5; with the index written
//! `((u8 **)(base + 0xE12C))[arg0]` (found by an existing family) 0. `symbol_address_local` already offers the base, but
//! as a plain local (a frame home at -O1), and `global_store_forward` skips pointer globals; neither offers the pair.
//!
//! Children: both edits together first, then each alone (the base as a `register` local; the read-back for any global,
//! pointer globals included).

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_register_base_global_forward",
    families: &["ido_register_base_global_forward"],
    needs: &["source", "name"],
    order: 1516,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_register_base_global_forward";
const MAX_CHILDREN: usize = 6;

fn is_ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(is_ident_char)
}

/// Byte offsets of `word` in `line` as a whole identifier.
fn word_at(line: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = line[from..].find(word) {
        let at = from + i;
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        if !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char) { out.push(at); }
        from = at + word.len();
    }
    out
}

fn mentions(line: &str, word: &str) -> bool { !word_at(line, word).is_empty() }

fn replace_word(line: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for at in word_at(line, word) {
        out.push_str(&line[last..at]);
        out.push_str(with);
        last = at + word.len();
    }
    out.push_str(&line[last..]);
    out
}

/// Whether `word` is assigned on this line (`w =`, `w +=`, `w++`, `++w`), not only read.
fn writes(line: &str, word: &str) -> bool {
    word_at(line, word).into_iter().any(|at| {
        let before = line[..at].trim_end();
        let after = line[at + word.len()..].trim_start();
        if before.ends_with("++") || before.ends_with("--") || after.starts_with("++") || after.starts_with("--") { return true; }
        if before.ends_with('.') || before.ends_with("->") { return false; }
        let ops = ["=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="];
        ops.iter().any(|op| after.starts_with(op) && !(*op == "=" && after.starts_with("==")))
    })
}

/// The function's body split into lines, with what surrounds it.
struct Body { head: String, lines: Vec<String>, tail: String }

fn body(source: &str, name: &str) -> Option<Body> {
    let chars: Vec<char> = source.chars().collect();
    let (start, end) = super::csource::find(&chars, &cs(name))?;
    let clean = super::csource::blank(&chars);
    let open = (start..end.min(clean.len())).find(|&i| clean[i] == '{')?;
    let close = (open..end.min(clean.len())).rev().find(|&i| clean[i] == '}')?;
    let head: String = chars[..open + 1].iter().collect();
    let inner: String = chars[open + 1..close].iter().collect();
    let tail: String = chars[close..].iter().collect();
    Some(Body { head, lines: inner.split('\n').map(str::to_string).collect(), tail })
}

fn join(b: &Body, lines: &[String]) -> String { format!("{}{}{}", b.head, lines.join("\n"), b.tail) }

/// Brace depth at the start of each line (0: the function's own level).
fn depths(lines: &[String]) -> Vec<i32> {
    let mut d = 0;
    lines.iter().map(|l| { let here = d; for c in l.chars() { d += (c == '{') as i32 - (c == '}') as i32; } here }).collect()
}

/// `extern T NAME[...];` (arrays: (name, element type)) and `extern T NAME;` / `extern T *NAME;` (scalars: names).
fn externs(outside: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut arrays, mut scalars) = (vec![], vec![]);
    for line in outside.lines() {
        let Some(rest) = line.trim().strip_prefix("extern ") else { continue };
        let Some(decl) = rest.trim_end().strip_suffix(';') else { continue };
        if decl.contains('(') || decl.contains(',') || decl.contains('=') { continue; }
        if let Some(open) = decl.find('[') {
            if !decl.ends_with(']') { continue; }
            let left = decl[..open].trim_end();
            let Some(sp) = left.rfind(|c: char| !is_ident_char(c)) else { continue };
            let (ty, nm) = (left[..sp + 1].trim(), &left[sp + 1..]);
            if is_ident(nm) && !ty.is_empty() && !ty.contains('*') && !ty.split_whitespace().any(|w| w == "const" || w == "volatile") {
                arrays.push((nm.to_string(), ty.to_string()));
            }
        } else {
            let nm = decl.trim_end().rsplit(|c: char| !is_ident_char(c)).next().unwrap_or("");
            if is_ident(nm) && nm.len() < decl.trim().len() { scalars.push(nm.to_string()); }
        }
    }
    (arrays, scalars)
}

fn indent_of(line: &str) -> &str { &line[..line.len() - line.trim_start().len()] }

/// A local declaration `[register] T [*]name;` with no initialiser: the name.
fn declared(line: &str) -> Option<String> {
    let t = line.trim();
    let decl = t.strip_suffix(';')?.trim_end();
    if decl.contains(['=', '(', '[', ',']) { return None; }
    let nm = decl.rsplit(|c: char| !is_ident_char(c)).next()?;
    let ty = decl[..decl.len() - nm.len()].trim();
    let first = ty.split_whitespace().next()?;
    if !is_ident(nm) || ty.is_empty() || ["return", "goto", "case", "else", "do"].contains(&first) { return None; }
    Some(nm.to_string())
}

/// `&D` through a register base: `register T *base; base = D;` and every `D + ...` read through `base`.
fn with_base(source: &str, name: &str) -> Vec<String> {
    let Some(b) = body(source, name) else { return vec![] };
    let (arrays, _) = externs(&b.head);
    let depth = depths(&b.lines);
    let mut out = vec![];
    for (array, ty) in arrays {
        let uses: Vec<(usize, usize)> = b.lines.iter().enumerate().flat_map(|(i, l)| word_at(l, &array).into_iter().map(move |at| (i, at))).collect();
        if uses.len() < 2 { continue; }
        // Only `D + k` reads: no `&D`, `D[i]`, `D - k` or a store through it, so the base is the same address
        let plain = uses.iter().all(|&(i, at)| {
            let line = &b.lines[i];
            let after = line[at + array.len()..].trim_start();
            let before = line[..at].trim_end();
            after.starts_with('+') && !after.starts_with("++") && !after.starts_with("+=") && !before.ends_with('&')
                && !before.ends_with('.') && !before.ends_with("->")
        });
        if !plain { continue; }
        let first = uses[0].0;
        if depth[first] != 0 || declared(&b.lines[first]).is_some() { continue; }
        // A loop or label above the first use would read the base before it is set on the way back
        if b.lines[..first].iter().any(|l| l.contains("goto") || l.trim_end().ends_with(':') || l.contains("while") || l.contains("for (")) { continue; }
        let base = if mentions(source, "base") { format!("base_{array}") } else { "base".to_string() };
        let mut lines: Vec<String> = b.lines.iter().map(|l| replace_word(l, &array, &base)).collect();
        let indent = indent_of(&b.lines[first]).to_string();
        lines.insert(first, format!("{indent}{base} = {array};"));
        // The declaration goes first among the locals: IDO gives register locals their registers in declaration order
        let top = b.lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
        let decl_indent = indent_of(&b.lines[top]).to_string();
        lines.insert(top, format!("{decl_indent}register {ty} *{base};"));
        out.push(join(&b, &lines));
    }
    out
}

/// `t = e; G = t;` with `t` only read afterwards: `G = e;` and every later `t` read as `G`.
fn forwarded(source: &str, name: &str) -> Vec<String> {
    let Some(b) = body(source, name) else { return vec![] };
    let (_, scalars) = externs(&b.head);
    let depth = depths(&b.lines);
    let mut out = vec![];
    for (d, decl) in b.lines.iter().enumerate() {
        let Some(t) = declared(decl) else { continue };
        if scalars.contains(&t) || b.lines.iter().any(|l| l.contains(&format!("&{t}"))) { continue; }
        let written: Vec<usize> = (0..b.lines.len()).filter(|&i| i != d && writes(&b.lines[i], &t)).collect();
        let [w] = written[..] else { continue };
        let line = b.lines[w].trim();
        let Some(expr) = line.strip_prefix(t.as_str()).and_then(|r| r.trim_start().strip_prefix('=')).and_then(|r| r.trim().strip_suffix(';')) else { continue };
        if depth[w] != 0 || mentions(expr, &t) || expr.contains(';') { continue; }
        // The store follows, at the same level, with nothing between reading `t` or the global
        let Some(s) = (w + 1..b.lines.len()).find(|&i| mentions(&b.lines[i], &t)) else { continue };
        let store = b.lines[s].trim();
        let Some(glob) = store.strip_suffix(';').and_then(|r| r.split_once('=')).and_then(|(g, v)| (v.trim() == t).then(|| g.trim().to_string())) else { continue };
        if depth[s] != 0 || !scalars.contains(&glob) || mentions(expr, &glob) { continue; }
        if b.lines[w + 1..s].iter().any(|l| mentions(l, &glob)) { continue; }
        if b.lines[s + 1..].iter().any(|l| writes(l, &glob)) { continue; }
        let indent = indent_of(&b.lines[w]).to_string();
        let mut lines = vec![];
        for (i, l) in b.lines.iter().enumerate() {
            if i == d || i == s { continue; }
            if i == w { lines.push(format!("{indent}{glob} = {expr};")); continue; }
            lines.push(if i > s { replace_word(l, &t, &glob) } else { l.clone() });
        }
        out.push(join(&b, &lines));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let (src, nm): (String, String) = (source.iter().collect(), name.iter().collect());
    let (based, fwd) = (with_base(&src, &nm), forwarded(&src, &nm));
    let mut texts: Vec<String> = vec![];
    for f in &fwd {
        texts.extend(with_base(f, &nm));
    }
    texts.extend(based);
    texts.extend(fwd);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for t in texts {
        if t != src && !out.iter().any(|(_, o)| o.iter().copied().eq(t.chars())) { out.push((cs(FAMILY), cs(&t))); }
        if out.len() >= MAX_CHILDREN { break; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_register_base_global_forward.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern u8 D_80110A00[];\nextern u8 *D_8011F230;\nextern u8 *D_8011FCB0;\nextern s32 D_8011FC80;\nextern u8 *D_8011F220;\nextern u8 D_8011EF21;\n\nvoid func_80050520(u8 arg0) {\n    register u8 *temp;\n    D_8011EF21 = arg0;\n    temp = *(u8 **)(D_80110A00 + arg0 * 4 + 0xE12C);\n    D_8011F230 = temp;\n    D_8011FCB0 = D_80110A00 + 0x80;\n    D_8011FC80 = *(s32 *)(temp + 0x674C);\n    D_8011F220 = temp + 8;\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80050520")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_pair_comes_first_as_one_child() {
        let r = kids(SRC);
        let want = "void func_80050520(u8 arg0) {\n    register u8 *base;\n    D_8011EF21 = arg0;\n    base = D_80110A00;\n    D_8011F230 = *(u8 **)(base + arg0 * 4 + 0xE12C);\n    D_8011FCB0 = base + 0x80;\n    D_8011FC80 = *(s32 *)(D_8011F230 + 0x674C);\n    D_8011F220 = D_8011F230 + 8;\n}\n";
        assert!(r[0].ends_with(want), "{}", r[0]);
    }

    #[test]
    fn each_half_is_offered_alone_too() {
        let r = kids(SRC);
        assert!(r.iter().any(|t| t.contains("register u8 *base;\n    register u8 *temp;") && t.contains("D_8011F230 = temp;")), "{r:?}");
        assert!(r.iter().any(|t| !t.contains("temp") && !t.contains("base") && t.contains("D_8011F220 = D_8011F230 + 8;")), "{r:?}");
    }

    #[test]
    fn an_array_indexed_or_taken_by_address_keeps_its_name() {
        let src = SRC.replace("D_8011FCB0 = D_80110A00 + 0x80;", "D_8011FCB0 = &D_80110A00[0x80];");
        assert!(kids(&src).iter().all(|t| !t.contains("register u8 *base")));
    }

    #[test]
    fn a_temporary_written_twice_or_a_global_written_later_is_not_forwarded() {
        let twice = SRC.replace("D_8011F220 = temp + 8;", "temp = temp + 8;\n    D_8011F220 = temp;");
        assert!(kids(&twice).iter().all(|t| t.contains("temp")));
        let later = SRC.replace("D_8011F220 = temp + 8;", "D_8011F230 = 0;\n    D_8011F220 = temp + 8;");
        assert!(kids(&later).iter().all(|t| t.contains("temp")));
    }

    #[test]
    fn a_first_use_inside_a_block_gets_no_base() {
        let src = SRC.replace("    temp = *(u8 **)(D_80110A00 + arg0 * 4 + 0xE12C);\n", "    if (arg0) {\n        D_8011FC80 = *(s32 *)(D_80110A00 + 4);\n    }\n    temp = *(u8 **)(D_80110A00 + arg0 * 4 + 0xE12C);\n");
        assert!(kids(&src).iter().all(|t| !t.contains("register u8 *base")));
    }
}
