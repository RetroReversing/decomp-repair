//! Rust-only repair: IDO `-O1` loop counters that m2c wrote as word `register` locals wrapped by hand
//! (`register s32 i; i = 0; ... i = (i + 1) & 0xFF;`), written as the `register u8` counters the game declared
//! (`i++`), with any `register` word local the body never names narrowed to `u8` in the same child.
//!
//! IDO `-O1` gives every declared local a frame home of its declared width, `register` or not (a hypothesis read from
//! the output; `ido_register_byte_frame` measured it first: an unused `register s32` grows the frame by 8, an unused
//! `register u8` by nothing). A 114-instruction N64 list builder (IDO 5.3 `-O1 -mips1 -G 0`) stayed at 40 with every
//! instruction right but the frame `-0x50` against the target's `-0x48`. Its saved best had two counters
//! `register s32 var_s3, var_s4` stepped as `v = (v + 1) & 0xFF;` and an unused `register s32 var_s5` that the target's
//! saved-register list needs (deleting it moves `$s6`/`$s7` down: 125). Measured (one function, the exact judge):
//! the counters as `register u8` with `v++` alone 40, the unused local as `register u8` alone 40, both together 25
//! (the frame right, five register rows left), and the counters `u8` with the masks kept 479. So the child that pays is
//! the combination: `ido_register_byte_counter` offers it, `ido_register_byte_counter_only` the counters alone.
//!
//! Every child computes the same values: a counter assigned only literals up to 0xFF and `(v + 1) & 0xFF` holds a
//! byte, and a `u8`'s `++` wraps where the mask did. It declines a local whose address is taken, that is stepped any
//! other way (`++`, `+=`, a wider literal), or that is assigned anything else.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_register_byte_counter";
const ONLY: &str = "ido_register_byte_counter_only";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ONLY],
    needs: &["source", "name"],
    order: 143,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const WORD: [&str; 6] = ["s32", "int", "u32", "unsigned", "unsigned int", "signed int"];

type Edit = (usize, usize, String);

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

fn byte_literal(t: &str) -> bool {
    let t = t.trim();
    let t = t.strip_suffix(['u', 'U']).unwrap_or(t);
    let value = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    };
    value.is_some_and(|v| v <= 0xFF)
}

/// `[register] TYPE NAME;` lines at the top of the body: (name, type, register?, span of the type words).
struct Local {
    name: String,
    kind: String,
    register: bool,
    type_span: (usize, usize),
    line_end: usize,
}

fn locals(clean: &str, opening: usize, end: usize) -> Vec<Local> {
    let mut out = vec![];
    let mut at = opening + 1;
    while at < end {
        let stop = clean[at..end].find('\n').map_or(end, |p| at + p);
        let line = &clean[at..stop];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            at = stop + 1;
            continue;
        }
        let Some(decl) = trimmed.strip_suffix(';') else { break };
        if decl.contains(['=', '(', '{', '}']) {
            break;
        }
        // A pointer, array or list is no counter, but locals are declared after it too.
        if decl.contains([',', '[', '*']) {
            at = stop + 1;
            continue;
        }
        let words: Vec<&str> = decl.split_whitespace().collect();
        if words.len() < 2 || !words.iter().all(|w| ident(w)) || ["return", "goto", "break", "continue"].contains(&words[0]) {
            break;
        }
        let register = words[0] == "register";
        let skip = usize::from(register);
        if words.len() < skip + 2 {
            break;
        }
        let kind = words[skip..words.len() - 1].join(" ");
        let name = words[words.len() - 1].to_string();
        let lead = at + (line.len() - line.trim_start().len());
        let type_start = if register {
            let after = lead + "register".len();
            after + (clean[after..].len() - clean[after..].trim_start().len())
        } else {
            lead
        };
        let name_at = at + line.rfind(name.as_str()).unwrap_or(0);
        let type_end = clean[..name_at].trim_end().len();
        out.push(Local { name, kind, register, type_span: (type_start, type_end), line_end: (stop + 1).min(end) });
        at = stop + 1;
    }
    out
}

fn word_hits(text: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while at < to {
        let Some(p) = text[at..to].find(word) else { break };
        let s = at + p;
        let e = s + word.len();
        let before_ok = s == 0 || !is_word_char(b[s - 1]);
        let after_ok = e >= b.len() || !is_word_char(b[e]);
        let pre = text[..s].trim_end();
        if before_ok && after_ok && !pre.ends_with('.') && !pre.ends_with("->") {
            out.push(s);
        }
        at = e;
    }
    out
}

/// `(v + 1) & 0xFF` (or `(1 + v)`, `255`), whitespace and outer parentheses ignored.
fn masked_step(rhs: &str, name: &str) -> bool {
    let mut t: String = rhs.split_whitespace().collect();
    while t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t = t[1..t.len() - 1].to_string();
    }
    let forms = [format!("({name}+1)&"), format!("(1+{name})&")];
    forms.iter().any(|f| t.strip_prefix(f.as_str()).is_some_and(|m| matches!(m, "0xFF" | "0xff" | "0XFF" | "255")))
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// Whether `rhs` reads a byte the source declares unsigned: a `u8` variable, or a dereference or subscript of a `u8 *`
/// (or `u8` array) name.
fn byte_read(clean: &str, rhs: &str) -> bool {
    let mut t = rhs.trim();
    while t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t = t[1..t.len() - 1].trim();
    }
    let text = cs(clean);
    let declared = |tail: &str| re(&format!(r"\b(?:u8|unsigned\s+char){tail}")).search(&text, 0).is_some();
    let pointer = |n: &str| declared(&format!(r"\s*\*\s*{n}\b(?!\s*\[)"));
    let array = |n: &str| declared(&format!(r"\s+{n}\s*\[[^\]]*\](?!\s*\[)"));
    if let Some(name) = t.strip_prefix('*') {
        let name = name.trim();
        return ident(name) && (pointer(name) || array(name));
    }
    if let Some(open) = t.find('[') {
        let name = t[..open].trim();
        let inner = &t[open + 1..];
        let one = inner.strip_suffix(']').is_some_and(|i| balanced(i));
        return one && ident(name) && (pointer(name) || array(name));
    }
    ident(t) && declared(&format!(r"\s+{t}\b(?!\s*[\[(])"))
}

/// The edits that make `local` a `u8` counter, or `None` when it is not one.
fn counter_edits(clean: &str, local: &Local, end: usize) -> Option<Vec<Edit>> {
    let name = local.name.as_str();
    let mut edits = vec![(local.type_span.0, local.type_span.1, "u8".to_string())];
    let mut skip_to = 0usize;
    let mut steps = 0;
    for hit in word_hits(clean, name, local.line_end, end) {
        if hit < skip_to {
            continue;
        }
        let before = clean[..hit].trim_end();
        let after = clean[hit + name.len()..].trim_start();
        if before.ends_with("++") || before.ends_with("--") || after.starts_with("++") || after.starts_with("--") {
            return None;
        }
        if before.ends_with('&') {
            let pre = before[..before.len() - 1].trim_end();
            if !pre.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ')' || c == ']') {
                return None;
            }
        }
        let compound = ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op));
        if compound {
            return None;
        }
        if !(after.starts_with('=') && !after.starts_with("==")) {
            continue;
        }
        let for_init = before.strip_suffix('(').is_some_and(|b| {
            let b = b.trim_end();
            b.ends_with("for") && !b[..b.len() - 3].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        });
        // `*p = v = 0xC8;`: the chain passes on the byte `v` holds.
        let chained = before.strip_suffix('=').is_some_and(|b| !b.ends_with(['=', '!', '<', '>', '+', '-', '*', '/', '%', '&', '|', '^']));
        if !(before.ends_with(';') || before.ends_with('{') || before.ends_with('}') || before.ends_with(':') || for_init || chained) {
            return None;
        }
        let eq = hit + name.len() + (clean[hit + name.len()..].len() - after.len());
        // the right-hand side ends at its `;`, or at the `)` closing a `for` header's step
        let (stop, closer) = rhs_end(clean, eq + 1, end)?;
        let rhs = &clean[eq + 1..stop];
        if rhs.contains(['{', '}', '=', ',']) {
            return None;
        }
        if masked_step(rhs, name) && !chained {
            let (cut, text) = if closer == ';' { (stop + 1, format!("{name}++;")) } else { (stop, format!("{name}++")) };
            edits.push((hit, cut, text));
            steps += 1;
        } else if !byte_literal(rhs) && !byte_read(clean, rhs) {
            return None;
        }
        skip_to = stop;
    }
    (steps > 0).then_some(edits)
}

fn rhs_end(clean: &str, from: usize, end: usize) -> Option<(usize, char)> {
    let mut depth = 0i32;
    for (i, c) in clean[from..end].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some((from + i, ')')),
            ')' => depth -= 1,
            ';' if depth == 0 => return Some((from + i, ';')),
            '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

fn apply(source: &str, edits: &[Edit]) -> String {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut out = String::new();
    let mut at = 0;
    for (s, e, r) in ordered {
        if s < at {
            return source.to_string();
        }
        out.push_str(&source[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&source[at..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || !clean.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    if clean[opening..end].contains("volatile") {
        return vec![];
    }
    let declared = locals(&clean, opening, end);
    let mut counters: Vec<Edit> = vec![];
    let mut unused: Vec<Edit> = vec![];
    let mut dropped: Vec<Edit> = vec![];
    for local in &declared {
        if !local.register || !WORD.contains(&local.kind.as_str()) {
            continue;
        }
        if word_hits(&clean, &local.name, local.line_end, end).is_empty() {
            unused.push((local.type_span.0, local.type_span.1, "u8".to_string()));
            let line_start = clean[..local.type_span.0].rfind('\n').map_or(0, |p| p + 1);
            dropped.push((line_start, local.line_end, String::new()));
        } else if let Some(edits) = counter_edits(&clean, local, end) {
            counters.extend(edits);
        }
    }
    if counters.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    if !unused.is_empty() {
        let mut both = counters.clone();
        both.extend(unused);
        out.push((cs(FAMILY), cs(&apply(&text, &both))));
    }
    out.push((cs(if out.is_empty() { FAMILY } else { ONLY }), cs(&apply(&text, &counters))));
    if !dropped.is_empty() {
        let mut without = counters.clone();
        without.extend(dropped);
        out.push((cs(FAMILY), cs(&apply(&text, &without))));
    }
    out.retain(|(_, child)| child.as_slice() != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_register_byte_counter.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "void f(u8 a, u8 *t)\n{\n  register u8 x;\n  register s32 i;\n  register s32 n;\n  register s32 spare;\n  n = 0;\n  for (i = 0; i < t[a]; i = (i + 1) & 0xFF)\n  {\n    if (n >= 0xC8)\n    {\n      n = 0xC8;\n      break;\n    }\n    x = t[i];\n    n = (n + 1) & 0xFF;\n  }\n  g(n);\n}\n";

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn narrows_counters_and_the_unused_local_together() {
        let out = kids(BEST);
        let (family, child) = &out[0];
        assert_eq!(family, FAMILY);
        assert!(child.contains("register u8 i;"));
        assert!(child.contains("register u8 n;"));
        assert!(child.contains("register u8 spare;"));
        assert!(child.contains("i++)"));
        assert!(child.contains("n++;"));
        assert!(!child.contains("& 0xFF"));
        assert!(child.contains("n = 0xC8;"));
        assert!(!out[2].1.contains("spare"));
        assert!(out[2].1.contains("register u8 n;\n  n = 0;"), "{}", out[2].1);
        let (family, only) = &out[1];
        assert_eq!(family, ONLY);
        assert!(only.contains("register s32 spare;"));
        assert!(only.contains("register u8 n;"));
    }

    #[test]
    fn sees_locals_declared_after_a_pointer() {
        let src = BEST.replace("register s32 spare;", "register u8 *p;\n  register s32 spare;");
        assert!(kids(&src).iter().any(|(_, c)| !c.contains("spare")));
    }

    #[test]
    fn takes_a_counter_loaded_from_a_byte() {
        let loaded = BEST.replace("n = 0xC8;", "n = *t;");
        assert!(kids(&loaded)[0].1.contains("register u8 n;"));
        let chain = BEST.replace("n = 0xC8;", "*t = n = 0xC8;");
        assert!(kids(&chain)[0].1.contains("register u8 n;"));
        assert!(kids(&chain)[0].1.contains("*t = n = 0xC8;"));
        let subscript = BEST.replace("n = 0xC8;", "n = t[2];");
        assert!(kids(&subscript)[0].1.contains("register u8 n;"));
        let variable = BEST.replace("n = 0xC8;", "n = a;");
        assert!(kids(&variable)[0].1.contains("register u8 n;"));
        let word = loaded.replace("u8 *t", "s32 *t");
        assert!(kids(&word).iter().all(|(_, c)| c.contains("register s32 n;")));
    }

    #[test]
    fn declines_wide_literals_and_address_taken_counters() {
        let wide = BEST.replace("n = 0xC8;", "n = 0x1C8;");
        let out = kids(&wide);
        assert!(out.iter().all(|(_, c)| c.contains("register s32 n;")));
        let taken = BEST.replace("g(n);", "g(&n);");
        assert!(kids(&taken).iter().all(|(_, c)| c.contains("register s32 n;")));
        let none = BEST.replace("(i + 1) & 0xFF", "i + 1").replace("(n + 1) & 0xFF", "n + 2");
        assert!(kids(&none).is_empty());
    }
}
