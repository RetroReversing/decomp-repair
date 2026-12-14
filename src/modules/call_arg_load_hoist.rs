//! A call argument that is a plain load (`T[i]` of a declared array, or `*(T *)expr`) read into a local just before
//! the call: `f(S, D_tab[D_idx]);` becomes `T v = D_tab[D_idx]; f(S, v);`.
//!
//! Hypothesis, measured on one SN 2.8.1 `-G0 -mips3 -O2` N64 function (a 15-instruction leaf that passes a string
//! and a table element): written in the call, the element's address is built after the string's `lui $a0`; read into
//! a local first, the table's `lui`/`lw` come first, as the target has them (score 280 -> 0). `temporary_hoist`
//! never hoists a load out of a statement that holds a call, so nothing else wrote this child.
//! Each load argument alone and all of them together are offered, with the local declared at the function's top and
//! assigned before the call, and, when the call is the body's first statement, as an initialised declaration.

use super::arm_block_support::{brace_pairs, statements, KEYWORDS};
use super::csource::{find_char, rfind_char, strip};
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{close_paren, group, lstrip, re, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_arg_load_hoist",
    families: &["call_arg_load_hoist"],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "call_arg_load_hoist";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn decl_re() -> String {
    format!(r"(?:(?:unsigned|signed|struct|const|static|volatile)\s+)*{IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;")
}

/// The type of a load argument, `None` when it is not a plain load.
fn load_type(source: &[char], arg: &[char]) -> Option<String> {
    let arg = strip(arg);
    if arg.iter().any(|c| *c == '=') || st(arg).contains("++") || st(arg).contains("--") {
        return None;
    }
    // `*(T *)expr`: the cast names the type; the address may hold arithmetic but no call.
    let deref = cs(r"\*\s*\(\s*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s*\*\s*\)\s*(.+)");
    if let Some(m) = fullmatch(&[&deref], crate::pyre::DOTALL, arg) {
        let rest = group(arg, &m, 2);
        if re(&format!(r"{IDENT}\s*\(")).search(rest, 0).is_some() {
            return None;
        }
        let ty = st(group(arg, &m, 1));
        return if ty == "void" { None } else { Some(ty) };
    }
    // `X[i]`: X declared as an array of T in the file.
    let index = cs(r"([A-Za-z_]\w*)\s*\[([^\[\]()]+)\]");
    let m = fullmatch(&[&index], 0, arg)?;
    let base = st(group(arg, &m, 1));
    let decl = re(&format!(r"\b((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+{base}\s*\["));
    let d = decl.search(source, 0)?;
    let ty = st(group(source, &d, 1));
    if ty == "extern" || ty == "static" || ty == "struct" {
        return None;
    }
    Some(ty)
}

fn fresh(clean: &[char], taken: &[String]) -> String {
    let mut n = 0;
    loop {
        let name = if n == 0 { "arg_load".to_string() } else { format!("arg_load{}", n + 1) };
        if !taken.contains(&name) && re(&format!(r"\b{name}\b")).search(clean, 0).is_none() {
            return name;
        }
        n += 1;
    }
}

/// Where the function's declarations end (the position after the last leading declaration's line), and whether
/// `start` is the first statement after them.
fn declarations_end(source: &[char], part: &View) -> Option<(usize, Option<usize>)> {
    let clean = &part.clean;
    let decl = cs(&decl_re());
    let mut last: Option<usize> = None;
    let mut first_statement = None;
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        let s = strip(slice(clean, start, end));
        let first: &[char] = s.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).unwrap_or(&[]);
        if fullmatch(&[&decl], 0, s).is_none() || KEYWORDS.iter().any(|k| cs(k) == first) {
            first_statement = Some(start + (slice(clean, start, end).len() - lstrip(slice(clean, start, end)).len()));
            break;
        }
        last = Some(end);
    }
    let at = match last {
        Some(l) => find_char(source, '\n', l) + 1,
        None => find_char(source, '\n', part.opening) + 1,
    } as usize;
    Some((at, first_statement))
}

struct Call {
    start: usize,
    loads: Vec<(usize, usize, String)>,
}

fn calls(source: &[char], part: &View) -> Option<Vec<Call>> {
    let clean = &part.clean;
    let mut pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    pairs.sort();
    let kwre = re(&format!(r"(?:{})\b", KEYWORDS.join("|")));
    let call_re = re(&format!(r"\s*{IDENT}\s*\("));
    let mut found = vec![];
    for (bo, bc) in pairs {
        for (start, end) in statements(clean, bo as isize + 1, bc as isize)? {
            let text = rstrip(slice(clean, start, end));
            if text.last() != Some(&';') || kwre.match_at(lstrip(text), 0).is_some() {
                continue;
            }
            let body = &text[..text.len() - 1];
            let Some(m) = call_re.match_at(body, 0) else { continue };
            let open = m[1].unwrap() - 1;
            if close_paren(body, open) != Some(rstrip(body).len()) {
                continue;
            }
            let args_at = start + open + 1;
            let args = slice(clean, args_at, start + rstrip(body).len() - 1);
            let mut loads = vec![];
            for (a, b) in split_args(args) {
                let raw = slice(source, args_at + a, args_at + b);
                if let Some(ty) = load_type(source, raw) {
                    let lead = raw.len() - lstrip(raw).len();
                    let trail = raw.len() - rstrip(raw).len();
                    loads.push((args_at + a + lead, args_at + b - trail, ty));
                }
            }
            if !loads.is_empty() {
                let lead = text.len() - lstrip(text).len();
                found.push(Call { start: start + lead, loads });
            }
        }
    }
    Some(found)
}

fn child(source: &[char], part: &View, call: &Call, chosen: &[usize], initialised: bool) -> Option<Text> {
    let (decl_at, first) = declarations_end(source, part)?;
    if initialised && first != Some(call.start) {
        return None;
    }
    let line = (rfind_char(source, '\n', call.start) + 1) as usize;
    let seg = slice(source, line, call.start);
    let indent = if strip(seg).is_empty() { st(seg) } else { "    ".to_string() };
    let mut names: Vec<String> = vec![];
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut head = String::new();
    let mut decls = String::new();
    for &i in chosen {
        let (a, b, ty) = &call.loads[i];
        let name = fresh(&part.clean, &names);
        names.push(name.clone());
        let value = st(slice(source, *a, *b));
        if initialised {
            decls.push_str(&format!("{indent}{ty} {name} = {value};\n"));
        } else {
            decls.push_str(&format!("{indent}{ty} {name};\n"));
            head.push_str(&format!("{name} = {value};\n{indent}"));
        }
        edits.push((*a, *b, cs(&name)));
    }
    edits.push((call.start, call.start, cs(&head)));
    edits.push((decl_at, decl_at, cs(&decls)));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(found) = calls(source, &part) else { return vec![] };
    let mut out: Vec<Text> = vec![];
    for call in &found {
        let n = call.loads.len();
        let mut sets: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
        if n > 1 {
            sets.push((0..n).collect());
        }
        for set in &sets {
            for initialised in [false, true] {
                if let Some(t) = child(source, &part, call, set, initialised) {
                    if t != source && !out.contains(&t) {
                        out.push(t);
                    }
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_load_hoist.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void func_8003EC54(char *, s32);\nextern char D_80083AF0[];\nextern s32 D_8008B2A4[];\nextern s32 D_8008B3DC;\n\nvoid func_8002B2F0(void) {\n    func_8003EC54(D_80083AF0, D_8008B2A4[D_8008B3DC]);\n}\n";

    fn texts(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn hoists_a_table_element_argument() {
        let out = texts(SRC, "func_8002B2F0");
        assert!(out.iter().any(|t| t.contains("    s32 arg_load = D_8008B2A4[D_8008B3DC];\n    func_8003EC54(D_80083AF0, arg_load);")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("    s32 arg_load;\n") && t.contains("    arg_load = D_8008B2A4[D_8008B3DC];\n    func_8003EC54(D_80083AF0, arg_load);")), "{out:?}");
    }

    #[test]
    fn hoists_a_cast_dereference_after_other_statements() {
        let src = "void g(s32, s32);\nextern s32 D_1;\nvoid f(s32 *p) {\n    s32 a;\n\n    a = 1;\n    g(a, *(s32 *)(p + 4));\n}\n";
        let out = texts(src, "f");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    s32 arg_load;\n") && out[0].contains("    arg_load = *(s32 *)(p + 4);\n    g(a, arg_load);"), "{out:?}");
    }

    #[test]
    fn leaves_calls_and_plain_arguments_alone() {
        assert!(texts("void g(s32);\nextern s32 T[];\nvoid f(s32 i) {\n    g(i + 1);\n    g(T[h(i)]);\n}\n", "f").is_empty());
    }
}
