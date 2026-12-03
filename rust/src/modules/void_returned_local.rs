//! void_returned_local.py: a `void` function whose target hands back a LOCAL pointer in `$v0` is declared to return that local.
use super::integer_repair_support::{edit, split_args, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::returned_register_local::{copied_parameter, instructions, is_call, returned_register, variables};
use super::scaffold_strip;
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "void_returned_local";
const UNFENCED: &str = "void_returned_local_unfenced";
const LIMIT: usize = 2;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}
fn rstrip(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}

fn holds_call_result(asm: &[char], register: &str) -> bool {
    let rx = re(&format!(r"\${register}\s*,\s*\$v0\b"));
    let mut called = false;
    for (op, args) in instructions(asm) {
        if is_call(&op) {
            called = true;
        } else if called && ["move", "addu", "or", "daddu"].contains(&op.as_str()) && rx.match_at(&cs(&args), 0).is_some() {
            return true;
        }
    }
    false
}

fn ends_in_return(body: &[char]) -> bool {
    let b = rstrip(body);
    if b.len() < 2 {
        return false;
    }
    let tail = rstrip(&b[1..b.len() - 1]);
    let Some(last) = re(r"\breturn\b[^;{}]*;$").search(tail, 0) else { return false };
    let before = rstrip(&tail[..last[0].unwrap()]);
    let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
    depth == 0 && matches!(before.last(), None | Some(';') | Some('{') | Some('}'))
}

/// `(start, rhs)` of each `local = rhs;` assignment in `body`.
fn assignments(body: &[char], local: &str) -> Vec<(usize, Text)> {
    let r = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*(?P<rhs>[^;]*);", esc(local)));
    let g = r.names["rhs"];
    r.find_all(body).iter().map(|m| (m[0].unwrap(), grp(body, m, g).unwrap().to_vec())).collect()
}

fn stored_through(body: &[char], local: &str) -> usize {
    let l = esc(local);
    re(&format!(
        r"\(\s*{l}\s*,[^;=]*\)\s*=(?!=)|(?<![\w.>]){l}\s*->[^;=]*=(?!=)|\*\s*\(?\s*{l}\b[^;=]*=(?!=)"
    ))
    .find_all(body)
    .len()
}

fn candidates(part: &View, params: &[Text], register: &str, asm: &[char]) -> Vec<(String, String, usize)> {
    let vars = variables(part, params);
    let body = &part.clean[part.opening..part.end];
    let copied = copied_parameter(asm, register);
    let call_result = holds_call_result(asm, register);
    let call_rx = re(&format!(r"\s*(?:\([^()]*\)\s*)?{IDENT}\s*\("));
    let named_rx = re(&format!(r"\w+_{register}\Z"));
    let mut ranked: Vec<(i64, i64, i64, String, String)> = vec![];
    for (local, v) in &vars {
        let Some((kind, index)) = v else { continue };
        if kind.contains('[') || !kind.contains('*') {
            continue;
        }
        let found = assignments(body, local);
        if let Some(i) = index {
            if copied == Some(*i as u32) {
                ranked.push((1, 0, 0, local.clone(), kind.clone()));
            }
            continue;
        }
        if found.is_empty() {
            continue;
        }
        let named = named_rx.match_at(&cs(local), 0).is_some();
        let from_call = found.iter().any(|(_, rhs)| call_rx.match_at(rhs, 0).is_some());
        if named || (call_result && from_call) {
            ranked.push((
                if named { 0 } else { 2 },
                -(stored_through(body, local) as i64),
                -(found.last().unwrap().0 as i64),
                local.clone(),
                kind.clone(),
            ));
        }
    }
    ranked.sort();
    ranked.truncate(LIMIT);
    ranked
        .into_iter()
        .map(|(_, _, _, local, kind)| {
            let first = assignments(body, &local).first().map_or(0, |a| a.0);
            (local, kind, first)
        })
        .collect()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut out = returning(source, name, asm, header, FAMILY);
    if let Some(opened) = scaffold_strip::unfence(source, name) {
        let seen: Vec<Text> = out.iter().map(|(_, t)| t.clone()).collect();
        for (family, text) in returning(&opened, name, asm, header, UNFENCED) {
            if !seen.contains(&text) {
                out.push((family, text));
            }
        }
    }
    out
}

fn returning(source: &[char], name: &[char], asm: &[char], header: &[char], family: &str) -> Vec<(String, Text)> {
    let Some(register) = returned_register(asm) else { return vec![] };
    if re(r"a[0-3]\Z").match_at(&cs(&register), 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let n = tx(&escape(name));
    let head_src = rstrip(&part.clean[..part.opening]);
    let hrx = re(&format!(r"(?P<result>[^;{{}}]*?)\b{n}\s*\((?P<params>[^()]*)\)\s*$"));
    let Some(head) = hrx.search(head_src, 0) else { return vec![] };
    let (gr, gp) = (hrx.names["result"], hrx.names["params"]);
    let result = grp(head_src, &head, gr).unwrap();
    let Some(void) = re(r"\bvoid\s*$").search(result, 0) else { return vec![] };
    let vs = void[0].unwrap();
    let lead = &result[..vs];
    let line = match lead.iter().rposition(|&c| c == '\n') {
        Some(i) => &lead[i + 1..],
        None => lead,
    };
    if fullmatch(&[&cs(r"\s*(?:(?:static|inline|extern)\s+)*")], 0, line).is_none() {
        return vec![];
    }
    if re(&format!(r"\bvoid\s+{n}\s*\(")).search(header, 0).is_some() {
        return vec![];
    }
    let text_params = grp(head_src, &head, gp).unwrap();
    let st = super::csource::strip(text_params);
    let params: Vec<Text> = if st.is_empty() || st == cs("void").as_slice() {
        vec![]
    } else {
        split_args(st).into_iter().map(|(a, b)| st[a..b].to_vec()).collect()
    };
    let body = &part.clean[part.opening..part.end];
    let bare = re(r"\breturn\s*;").find_all(body);
    let result_at = head[2 * gr].unwrap() + vs;
    let protos = finditer(
        &re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?void(?=\s+{n}\s*\([^;{{}}]*\)\s*;)")),
        &part.clean[..part.opening],
        0,
        part.opening,
    );
    let mut res = vec![];
    for (local, kind, first) in candidates(&part, &params, &register, asm) {
        let found = assignments(body, &local);
        let early: Vec<usize> = if found.is_empty() {
            vec![]
        } else {
            (0..bare.len()).filter(|&i| bare[i][0].unwrap() < first).collect()
        };
        let late: Vec<usize> = (0..bare.len()).filter(|i| !early.contains(i)).collect();
        let forms = [(kind.clone(), local.clone()), ("s32".to_string(), format!("(s32) {local}"))];
        for (new_type, value) in forms {
            let mut edits: Vec<Edit> = vec![(result_at, result_at + 4, cs(&new_type))];
            for m in &protos {
                let e = m[1].unwrap();
                edits.push((e - 4, e, cs(&new_type)));
            }
            for &i in &late {
                edits.push((part.opening + bare[i][0].unwrap(), part.opening + bare[i][1].unwrap(), cs(&format!("return {value};"))));
            }
            if !ends_in_return(body) || (!early.is_empty() && early.contains(&(bare.len() - 1))) {
                let close = part.opening + rstrip(body).len() - 1;
                let lead = if part.clean[close - 1] == '\n' { "" } else { "\n" };
                edits.push((close, close, cs(&format!("{lead}    return {value};\n"))));
            }
            let text = edit(source, &edits);
            if text != source {
                res.push((family.to_string(), text));
            }
        }
    }
    res
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_returned_local.variants" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
