//! call_args_before_stores: a call whose arguments read memory, just after assignments that store to a global or
//! through a pointer, with those arguments read first into new block-scoped locals:
//! `saved = G; G = s; f(p->a, p->b);` as `{ __typeof__((p->a) + 0) callArg = p->a; ...; saved = G; G = s;
//! f(callArg, callArg1); }`.
//!
//! sched1 may not move a load above a store that might alias it, so in source order the argument loads stay after the
//! global's store, and the store's own load and the call's delay slot are scheduled around them. The target loaded the
//! arguments first (`lw $a0, 0x14($s3); lhu $a1, 0x30($s3); lw $s0, %lo(G)($v0); jal; sw $s5, %lo(G)($v0)`): a
//! 714-instruction N64 model loader (SN64 GCC 2.8.1 `-O2 -mfp64`) went 3395 -> 2425 with one child. The locals take
//! the arguments' promoted types (`(a) + 0`): a `u16` local cost 760 of that where an `int` one did not. One child per
//! number of preceding assignments moved over (the nearest first), up to three.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_args_before_stores",
    families: &["call_args_before_stores"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "call_args_before_stores";
const LIMIT: usize = 8;
const MOVED: usize = 3;
const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "switch", "case", "default", "return", "goto", "break", "continue", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Index of the bracket closing the one at `open`, or `None`.
fn closing(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in text.iter().enumerate().skip(open) {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// Top-level comma-separated pieces of `text`.
fn split_args(text: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for c in text.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// An argument worth reading early: not a plain name or literal, no assignment, increment or call to a function (a
/// lower-case name before `(`; upper-case names are taken for macros).
fn hoistable(arg: &str) -> bool {
    let plain = re(&format!(r"^(?:{IDENT}|-?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)$"));
    if arg.is_empty() || plain.search(&cs(arg), 0).is_some() {
        return false;
    }
    if arg.contains("++") || arg.contains("--") || re(r"[^=!<>]=(?!=)").search(&cs(arg), 0).is_some() {
        return false;
    }
    let call = re(&format!(r"\b({IDENT})\s*\("));
    let text = cs(arg);
    for m in call.find_all(&text) {
        let name = st(&text[m[2].unwrap()..m[3].unwrap()]);
        if name.chars().any(|c| c.is_ascii_lowercase()) && !re(r"^(?:[su](?:8|16|32|64)|f32|f64|int|char|short|long|unsigned|signed|void|float|double)$").search(&cs(&name), 0).is_some() {
            return false;
        }
    }
    true
}

/// The written variable of a simple assignment statement (`x = e`, `x op= e`, `x++`), the left side's text, or `None`.
fn assigned(stmt: &str) -> Option<String> {
    let s = stmt.trim();
    let first = re(&format!(r"^({IDENT})")).search(&cs(s), 0).map(|m| st(&cs(s)[m[2].unwrap()..m[3].unwrap()]));
    if let Some(w) = &first {
        if KEYWORDS.contains(&w.as_str()) {
            return None;
        }
    }
    // a declaration: two names in a row, or a type then `*`
    if re(&format!(r"^{IDENT}\s+\**\s*{IDENT}")).search(&cs(s), 0).is_some() || re(&format!(r"^{IDENT}\s*\*+\s*{IDENT}\s*=")).search(&cs(s), 0).is_some() {
        return None;
    }
    let step = re(r"^([^;{}=]+?)\s*(?:\+\+|--)$");
    if let Some(m) = step.search(&cs(s), 0) {
        return Some(st(&cs(s)[m[2].unwrap()..m[3].unwrap()]));
    }
    let assign = re(r"^([^;{}=]+?)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)[^;{}]+$");
    assign.search(&cs(s), 0).map(|m| st(&cs(s)[m[2].unwrap()..m[3].unwrap()]))
}

fn declared(text: &str, name: &str) -> bool {
    re(&format!(r"[\w*]\s+\**\s*\b{name}\s*[;,=)\[]")).search(&cs(text), 0).is_some()
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(text), 0).is_some()
}

/// The names a left side writes or reads: every identifier in it.
fn names(text: &str) -> Vec<String> {
    let t = cs(text);
    re(&format!(r"\b{IDENT}\b")).find_all(&t).into_iter().map(|m| st(&t[m[0].unwrap()..m[1].unwrap()])).collect()
}

fn fresh(source: &str, count: usize) -> Vec<String> {
    let mut out = vec![];
    let mut k = 0;
    while out.len() < count {
        let name = if k == 0 { "callArg".to_string() } else { format!("callArg{k}") };
        if !mentions(source, &name) {
            out.push(name);
        }
        k += 1;
    }
    out
}

/// Start of the statement that ends with the `;` at `semi` (just after the previous `;`, `{`, `}` or `:` at depth 0),
/// with its text; `None` when a bracket is open across it.
fn statement_before(clean: &[char], lo: usize, semi: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut k = semi;
    while k > lo {
        let c = clean[k - 1];
        match c {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ';' | '{' | '}' | ':' if depth == 0 => return Some(k),
            _ => {}
        }
        k -= 1;
    }
    Some(lo)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let function = st(&clean[..part.end]);
    let head_start = function[..part.opening].rfind(|c| c == ';' || c == '}').map_or(0, |k| k + 1);
    let whole = st(&clean[head_start..part.end]);
    let source_text = st(source);
    let call = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT})\s*\("));
    let mut out: Vec<(String, Text)> = vec![];
    for m in call.find_all(&clean[lo..hi]) {
        let callee = st(&clean[lo + m[4].unwrap()..lo + m[5].unwrap()]);
        if KEYWORDS.contains(&callee.as_str()) {
            continue;
        }
        let open = lo + m[1].unwrap() - 1;
        let Some(close) = closing(clean, open) else { continue };
        let after: String = clean[close + 1..hi].iter().take_while(|c| c.is_whitespace() || **c == ';').collect();
        if !after.contains(';') {
            continue;
        }
        let semi = close + 1 + after.find(';').unwrap();
        let start = lo + m[4].unwrap();
        let args = split_args(&st(&clean[open + 1..close]));
        let lift: Vec<usize> = (0..args.len()).filter(|&k| hoistable(&args[k])).collect();
        if lift.is_empty() {
            continue;
        }
        // the simple assignments just before the call, nearest first
        let mut moved: Vec<(usize, String)> = vec![];
        let mut end = start;
        while moved.len() < MOVED {
            let mut j = end;
            while j > lo && clean[j - 1].is_whitespace() {
                j -= 1;
            }
            if j <= lo || clean[j - 1] != ';' {
                break;
            }
            let Some(s) = statement_before(clean, lo, j - 1) else { break };
            let text = st(&clean[s..j - 1]);
            let Some(lhs) = assigned(&text) else { break };
            let mut s2 = s;
            while s2 < j && clean[s2].is_whitespace() {
                s2 += 1;
            }
            moved.push((s2, lhs));
            end = s2;
        }
        let mut written: Vec<String> = vec![];
        let mut stores = false;
        for (s2, lhs) in moved.iter() {
            let bare = re(&format!(r"^{IDENT}$")).search(&cs(lhs.trim()), 0).is_some();
            if !bare || !declared(&whole, lhs.trim()) {
                stores = true;
            }
            for w in names(lhs) {
                if !written.contains(&w) {
                    written.push(w);
                }
            }
            if !stores || lift.iter().any(|&k| written.iter().any(|w| mentions(&args[k], w))) {
                continue;
            }
            let indent: String = {
                let line = clean[..*s2].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                clean[line..*s2].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
            };
            let temps = fresh(&source_text, lift.len());
            let mut text = String::from("{\n");
            for (t, &k) in temps.iter().zip(&lift) {
                text.push_str(&format!("{indent}  __typeof__(({}) + 0) {t} = {};\n", args[k], args[k]));
            }
            let middle = st(&source[*s2..start]);
            for line in middle.trim_end().split('\n') {
                let l = line.trim_start();
                if !l.is_empty() {
                    text.push_str(&format!("{indent}  {l}\n"));
                }
            }
            let mut new_args = args.clone();
            for (t, &k) in temps.iter().zip(&lift) {
                new_args[k] = t.clone();
            }
            text.push_str(&format!("{indent}  {}({});\n{indent}}}", st(&source[start..open]).trim_end(), new_args.join(", ")));
            let child = edit(source, &[(*s2, semi + 1, cs(&text))]);
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((FAMILY.to_string(), child));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_args_before_stores.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn arguments_are_read_before_the_global_store() {
        let src = "void f(Rec *model, s32 stream) {\n    s32 saved;\n\n    saved = D_8005E9FC;\n    D_8005E9FC = stream;\n    g(model->list, model->count);\n    D_8005E9FC = saved;\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 2, "{k:?}");
        assert!(
            k[0].contains("    saved = D_8005E9FC;\n    {\n      __typeof__((model->list) + 0) callArg = model->list;\n      __typeof__((model->count) + 0) callArg1 = model->count;\n      D_8005E9FC = stream;\n      g(callArg, callArg1);\n    }\n    D_8005E9FC = saved;\n"),
            "{}",
            k[0]
        );
        assert!(k[1].contains("    {\n      __typeof__((model->list) + 0) callArg = model->list;\n      __typeof__((model->count) + 0) callArg1 = model->count;\n      saved = D_8005E9FC;\n      D_8005E9FC = stream;\n      g(callArg, callArg1);\n    }\n"), "{}", k[1]);
    }

    #[test]
    fn macros_and_plain_arguments() {
        let k = kids("void f(u8 *m, s32 s) {\n    *gp = s;\n    h(PTR(m, 0x14), U16(m, 0x30), s, 4);\n}\n");
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].contains("callArg = PTR(m, 0x14);") && k[0].contains("h(callArg, callArg1, s, 4);"), "{}", k[0]);
    }

    #[test]
    fn left_alone() {
        // only locals written before the call; an argument reads what was stored; an argument calls a function; a
        // declaration before the call
        assert!(kids("void f(Rec *p) {\n    s32 x;\n\n    x = 1;\n    g(p->a, x);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 s) {\n    p->a = s;\n    g(p->a);\n}\n").is_empty());
        assert!(kids("void f(Rec *p, s32 s) {\n    G = s;\n    g(h(p));\n}\n").is_empty());
        assert!(kids("void f(Rec *p) {\n    s32 x = G;\n    g(p->a);\n}\n").is_empty());
    }
}
