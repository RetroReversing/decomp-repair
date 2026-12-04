//! returned_register_local.py: the local the target returns, read off the register its epilogue copies into `$v0`.
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{finditer, re};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "returned_register_local";
const LIMIT: usize = 4;
type Text = Vec<char>;

const CONDITIONAL: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl";
const CALLS: &str = "jal jalr bal bgezal bltzal bgezall bltzall";
const JUMPS: &str = "b j jr";
const STORES: &str = "sb sh sw sd swc1 sdc1";

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn inset(set: &str, w: &str) -> bool {
    set.split(' ').any(|x| x == w)
}
/// `op in flow.CALLS`.
pub fn is_call(op: &str) -> bool {
    inset(CALLS, op)
}
fn flow(op: &str) -> bool {
    inset(CALLS, op) || inset(CONDITIONAL, op) || inset(JUMPS, op)
}
fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}

fn qualifier() -> &'static str {
    r"(?:(?:const|volatile|unsigned|signed|struct|union|enum)\s+)"
}

/// `_instructions(asm)`: `(op, args)` rows.
pub fn instructions(asm: &[char]) -> Vec<(String, String)> {
    let line_rx = re(r"^\s*(?:/\*.*?\*/)?\s*(?P<op>[a-z][\w.]*)\s*(?P<args>[^\n]*)$");
    let (gop, gargs) = (line_rx.names["op"], line_rx.names["args"]);
    let mut out = vec![];
    for line in super::csource::splitlines(asm) {
        if let Some(m) = line_rx.match_at(line, 0) {
            let s = strip(line);
            let op = tx(grp(line, &m, gop).unwrap());
            if !(s.starts_with(&cs(".")) || s.starts_with(&cs("glabel")) || s.starts_with(&cs("endlabel"))) && !op.ends_with(':') {
                out.push((op, tx(&strip(grp(line, &m, gargs).unwrap()))));
            }
        }
    }
    out
}

fn operands(args: &str) -> Vec<String> {
    let c = cs(args);
    re(r"\$(\w+)").find_all(&c).iter().map(|m| tx(&c[m[2].unwrap()..m[3].unwrap()])).collect()
}

/// `returned_register(asm)`.
pub fn returned_register(asm: &[char]) -> Option<String> {
    let rows = instructions(asm);
    let returns: Vec<usize> = rows.iter().enumerate().filter(|(_, (op, a))| op == "jr" && a == "$ra").map(|(i, _)| i).collect();
    if returns.len() != 1 {
        return None;
    }
    let v0 = re(r"\$v0\b");
    for (op, args) in rows[..(returns[0] + 2).min(rows.len())].iter().rev() {
        if op == "jr" {
            continue;
        }
        if flow(op) {
            return None;
        }
        if v0.match_at(&cs(args), 0).is_some() && !inset(STORES, op) {
            let o = operands(args);
            let source = if op == "move" && o.len() == 2 {
                o[1].clone()
            } else if (op == "addu" || op == "or" || op == "daddu") && o.len() == 3 && o[1..].iter().any(|x| x == "zero") {
                if o[1] == "zero" { o[2].clone() } else { o[1].clone() }
            } else {
                return None;
            };
            return if ["zero", "v0", "sp", "ra"].contains(&source.as_str()) { None } else { Some(source) };
        }
    }
    None
}

pub fn copied_parameter(asm: &[char], register: &str) -> Option<u32> {
    let copy = re(&format!(r"\${register}\s*,\s*\$(a[0-3])(?:\s*,\s*\$zero)?"));
    let start = re(&format!(r"\${register}\b"));
    for (op, args) in instructions(asm) {
        if flow(&op) {
            return None;
        }
        let a = cs(&args);
        if op == "move" || op == "addu" || op == "or" {
            if let Some(m) = fullmatch(&[&cs(&format!(r"\${register}\s*,\s*\$(a[0-3])(?:\s*,\s*\$zero)?"))], 0, &a) {
                let _ = &copy;
                let g = grp(&a, &m, 1).unwrap();
                return g[1].to_digit(10);
            }
        }
        if start.match_at(&a, 0).is_some() && !inset(STORES, &op) {
            return None;
        }
    }
    None
}

pub type Vars = Vec<(String, Option<(String, Option<usize>)>)>;

fn join_words(t: &[char]) -> String {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(tx).collect::<Vec<_>>().join(" ")
}

pub fn variables(part: &View, params: &[Text]) -> Vars {
    let mut found: Vars = vec![];
    let put = |found: &mut Vars, k: String, v: Option<(String, Option<usize>)>| match found.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 = v,
        None => found.push((k, v)),
    };
    let q = qualifier();
    let prx = format!(r"\s*(?P<type>{q}*{IDENT}(?:\s+|\s*(?:\*\s*)+))(?P<name>{IDENT})\s*");
    let pnames = re(&prx).names.clone();
    for (index, param) in params.iter().enumerate() {
        if let Some(m) = fullmatch(&[&cs(&prx)], 0, param) {
            put(&mut found, tx(grp(param, &m, pnames["name"]).unwrap()), Some((join_words(grp(param, &m, pnames["type"]).unwrap()), Some(index))));
        }
    }
    let drx = re(&format!(r"(?P<type>{q}*{IDENT}(?:\s+|\s*(?:\*\s*)+))(?P<name>{IDENT})\s*(?=[;=])"));
    let (gt, gn) = (drx.names["type"], drx.names["name"]);
    let clean = &part.clean;
    for hit in finditer(&drx, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let prefix = {
            let p = &clean[part.opening..hit[0].unwrap()];
            let mut e = p.len();
            while e > 0 && py_isspace(p[e - 1]) {
                e -= 1;
            }
            &p[..e]
        };
        let ty = grp(clean, &hit, gt).unwrap();
        let first = ty.split(|&c| py_isspace(c)).find(|w| !w.is_empty()).map(tx).unwrap_or_default();
        let not_types = ["return", "goto", "case", "else", "do", "sizeof", "typedef", "extern", "static"];
        let last_ok = prefix.last().map_or(true, |c| ";{}".contains(*c));
        if !last_ok || not_types.contains(&first.as_str()) || not_types.contains(&tx(&strip(ty)).as_str()) {
            continue;
        }
        let nm = tx(grp(clean, &hit, gn).unwrap());
        let v = if found.iter().any(|e| e.0 == nm) { None } else { Some((join_words(ty), None)) };
        put(&mut found, nm, v);
    }
    found.into_iter().filter(|(_, v)| v.is_some()).collect()
}

fn same(a: &str, b: &str) -> bool {
    let n = |s: &str| join_words(&cs(&s.replace('*', " * ")));
    n(a) == n(b)
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let Some(register) = returned_register(asm) else { return vec![] };
    let clean = &part.clean;
    let head_src: Text = {
        let h = &clean[..part.opening];
        let mut e = h.len();
        while e > 0 && py_isspace(h[e - 1]) {
            e -= 1;
        }
        h[..e].to_vec()
    };
    let hrx = re(&format!(r"(?P<result>[^;{{}}]*?)\b{}\s*\((?P<params>[^()]*)\)\s*$", tx(&escape(name))));
    let Some(head) = hrx.search(&head_src, 0) else { return vec![] };
    let result_raw = grp(&head_src, &head, hrx.names["result"]).unwrap().to_vec();
    let params_raw = grp(&head_src, &head, hrx.names["params"]).unwrap().to_vec();
    // re.sub(r'\b(?:static|inline|extern)\b', ' ', result)
    let sw = re(r"\b(?:static|inline|extern)\b");
    let mut spaced: Text = vec![];
    let mut last = 0;
    for m in sw.find_all(&result_raw) {
        spaced.extend_from_slice(&result_raw[last..m[0].unwrap()]);
        spaced.push(' ');
        last = m[1].unwrap();
    }
    spaced.extend_from_slice(&result_raw[last..]);
    let result_type = join_words(&spaced);
    let narrow = re(r"\b(?:[su](?:8|16)|char|short|f32|f64|float|double|void)\b");
    if result_type.is_empty() || narrow.search(&cs(&result_type), 0).is_some() {
        return vec![];
    }
    let rrx = re(r"\breturn\b\s*(?P<value>[^;]*);");
    let gv = rrx.names["value"];
    let body = &clean[part.opening..part.end];
    let returns = rrx.find_all(body);
    if returns.len() != 1 {
        return vec![];
    }
    let ret = &returns[0];
    let value_raw = grp(body, ret, gv).unwrap();
    if strip(value_raw).is_empty() {
        return vec![];
    }
    let value_at = part.opening + ret[2 * gv].unwrap();
    let value = strip(value_raw);
    if fullmatch(&[&cs(r"\s*}\s*")], 0, &clean[(part.opening + ret[1].unwrap()).min(part.end)..part.end]).is_none() {
        return vec![];
    }
    let params_text = strip(&params_raw);
    let params: Vec<Text> = if params_text.is_empty() || tx(&params_text) == "void" {
        vec![]
    } else {
        split_args(&params_text).into_iter().map(|(a, b)| params_text[a..b].to_vec()).collect()
    };
    let vars = variables(&part, &params);
    let cast = re(r"^\(\s*[^()]*\)\s*");
    let returned_text = match cast.search(&value, 0) {
        Some(m) => strip(&value[m[1].unwrap()..]),
        None => value.clone(),
    };
    let returned = tx(&returned_text);
    let own = re(&format!(r"\w+_{register}"));
    let is_own = |t: &[char]| fullmatch(&[&cs(&format!(r"\w+_{register}"))], 0, t).is_some();
    let _ = &own;
    if is_own(&returned_text) {
        return vec![];
    }
    let body_before: &[char] = {
        let end = value_at.saturating_sub(7);
        if end > part.opening { &clean[part.opening..end] } else { &[] }
    };
    let assigned = |local: &str, index: Option<usize>| -> bool {
        index.is_some() || re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(local))).search(body_before, 0).is_some()
    };
    let copied = copied_parameter(asm, &register);
    let mut ranked: Vec<(u8, String)> = vec![];
    for (local, v) in &vars {
        let (kind, index) = v.as_ref().unwrap();
        if *local == returned || kind.contains('[') || !assigned(local, *index) {
            continue;
        }
        if is_own(&cs(local)) {
            ranked.push((0, local.clone()));
        } else if index.is_some() && index.map(|i| i as u32) == copied {
            ranked.push((1, local.clone()));
        } else if kind.contains('*') && index.is_none() {
            ranked.push((2, local.clone()));
        }
    }
    ranked.sort();
    let mut result = vec![];
    for (_, local) in ranked.iter().take(LIMIT) {
        let kind = &vars.iter().find(|(k, _)| k == local).unwrap().1.as_ref().unwrap().0;
        let written = if same(kind, &result_type) { local.clone() } else { format!("({result_type}) {local}") };
        let mut rs = value_raw.to_vec();
        while rs.last().map_or(false, |&c| py_isspace(c)) {
            rs.pop();
        }
        let text = edit(source, &[(value_at, value_at + rs.len(), cs(&written))]);
        if text != source {
            result.push((cs(FAMILY), text));
        }
    }
    let _ = span;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_register_local.returned_register" => Some(opt(returned_register(&text(a[0])), |r| s(&cs(&r)))),
        "returned_register_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
