//! loop_param_reuse_repairs.py: a loop that reuses a parameter as its offset variable (`alias_variants`, `temp_variants`,
//! `variants(source, name, limit=8)`). Complete.
use super::integer_repair_support::{edit, view};
use super::local_inline_repairs::{plain, stored_before};
use super::loop_address_hoist_repairs::straight_path;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, lstrip, span, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;

const FAMILY_ALIAS: &str = "reused_param_alias";
const FAMILY_TEMP: &str = "dead_call_arg_temp";

fn parameters(clean: &[char], opening: usize, name: &[char]) -> Vec<Text> {
    let head = &clean[..opening];
    let ms = finditer(&re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", esc(name))), head, 0, head.len());
    let Some(m) = ms.last() else { return vec![] };
    let mut text = group(head, m, 1).to_vec();
    text.push(',');
    let (mut names, mut depth, mut start) = (vec![], 0i64, 0usize);
    let pointer = re(r"\(\s*\*\s*(\w+)\s*\)\s*\(");
    let last = re(r"(\w+)\s*(?:\[[^\]]*\])?\s*$");
    for (index, &c) in text.iter().enumerate() {
        if c == '(' {
            depth += 1;
        }
        if c == ')' {
            depth -= 1;
        }
        if c == ',' && depth == 0 {
            let piece = strip(&text[start..index]).to_vec();
            start = index + 1;
            if piece.is_empty() || piece == cs("void") {
                continue;
            }
            if let Some(p) = pointer.search(&piece, 0) {
                names.push(group(&piece, &p, 1).to_vec());
            } else if let Some(l) = last.search(&piece, 0) {
                names.push(group(&piece, &l, 1).to_vec());
            }
        }
    }
    names
}

pub fn alias_variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, base) = (&part.clean, part.opening + 1);
    let params = parameters(clean, part.opening, name);
    let body = &clean[base..part.end - 1];
    let unused: Vec<&Text> = params.iter().filter(|p| re(&format!(r"\b{}\b", st(p))).search(body, 0).is_none()).collect();
    let loop_head = re_m(r"^[ \t]*\w+\s*:(?!:)|\b(?:while|for|do)\b");
    let mut result: Vec<(&'static str, Text)> = vec![];
    for param in &params {
        let p = st(param);
        if unused.iter().any(|u| *u == param) || unused.is_empty() {
            continue;
        }
        let Some(assign) = re(&format!(r"(?<![\w.>])({p})\s*=(?!=)")).search(body, 0) else { continue };
        let a0 = assign[0].unwrap();
        let before = &body[..a0];
        let reads = finditer(&re(&format!(r"(?<![\w.>])\b{p}\b(?!\s*=(?!=))")), before, 0, before.len());
        let heads = finditer(&loop_head, before, 0, before.len());
        if reads.is_empty() || heads.is_empty() || reads.iter().map(|m| m[0].unwrap()).max() > heads.iter().map(|m| m[0].unwrap()).max() {
            continue;
        }
        if re(&format!(r"(?&)\s*{p}\b")).search(body, 0).is_some() {
            continue;
        }
        let after = &body[a0..];
        let spans: Vec<Edit> = finditer(&re(&format!(r"(?<![\w.>])\b{p}\b")), after, 0, after.len())
            .iter().map(|m| (base + a0 + m[0].unwrap(), base + a0 + m[1].unwrap(), unused[0].clone())).collect();
        result.push((FAMILY_ALIAS, edit(source, &spans)));
        let mut grp: Vec<Edit> = vec![];
        let decl_re = re_m(r"^[ \t]*(\w+)\s*=\s*([^;{}=]+);[ \t]*\n");
        for decl in finditer(&decl_re, before, 0, before.len()) {
            let local = st(group(before, &decl, 1));
            let expression = strip(group(before, &decl, 2)).to_vec();
            if re(&format!(r"\b{p}\b")).search(&expression, 0).is_none() || !plain(&expression) {
                continue;
            }
            let (d0, d1) = (decl[0].unwrap(), decl[1].unwrap());
            let rest = &body[d1..];
            let mut joined = body[..d0].to_vec();
            joined.extend_from_slice(rest);
            let changed = re(&format!(r"(?<![\w.>*]){local}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?&)\s*{local}\b")).search(&joined, 0).is_some();
            if changed || re(&format!(r"\b{local}\b")).search(rest, 0).is_none() {
                continue;
            }
            // its value was read before a store that a later read would see
            let stale = |u: &Vec<Option<usize>>| stored_before(body, d1, d1 + u[0].unwrap(), body.len(), &expression);
            if finditer(&re(&format!(r"\b{local}\b")), rest, 0, rest.len()).iter().any(stale) {
                continue;
            }
            let mut wrapped = cs("(");
            wrapped.extend_from_slice(&expression);
            wrapped.push(')');
            grp.push((base + d0, base + d1, vec![]));
            for u in finditer(&re(&format!(r"\b{local}\b")), rest, 0, rest.len()) {
                grp.push((base + d1 + u[0].unwrap(), base + d1 + u[1].unwrap(), wrapped.clone()));
            }
        }
        if !grp.is_empty() {
            let mut all = spans.clone();
            all.extend(grp);
            result.push((FAMILY_ALIAS, edit(source, &all)));
        }
    }
    result
}

pub fn temp_variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, base) = (&part.clean, part.opening + 1);
    let body = &clean[base..part.end - 1];
    let mut result = vec![];
    let mut locals: Vec<Text> = vec![];
    for m in finditer(&re_m(r"^[ \t]*(\w+)\s*=\s*[^;{}=]+;"), body, 0, body.len()) {
        let l = group(body, &m, 1).to_vec();
        if !locals.contains(&l) {
            locals.push(l);
        }
    }
    let lit = cs(r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)");
    let cpy = cs(r"[\w\s()*]+");
    for local in locals {
        let l = st(&local);
        let stores = finditer(&re_m(&format!(r"^[ \t]*{l}\s*=\s*([^;{{}}=]+);[ \t]*\n")), body, 0, body.len());
        let is_lit: Vec<bool> = stores.iter().map(|m| fullmatch(&[&lit], 0, strip(group(body, m, 1))).is_some()).collect();
        let copies: Vec<usize> = (0..stores.len()).filter(|&i| !is_lit[i] && fullmatch(&[&cpy], 0, group(body, &stores[i], 1)).is_some()).collect();
        if !is_lit.iter().any(|&b| b) || copies.is_empty() {
            continue;
        }
        // A global's store is seen elsewhere, so only a local's copy goes.
        let own = re_m(&format!(r"^[ \t]*(?!(?:return|goto|static|extern)\b)[A-Za-z_][\w ]*?[\s*]+{l}\s*(?:=[^;]*)?;"));
        if own.search(body, 0).is_none() || re(&format!(r"(?<!(?&))(?&)\s*{l}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let mut ok = true;
        for &ci in &copies {
            let m = &stores[ci];
            let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
            let stop = stores.iter().map(|s| s[0].unwrap()).filter(|&s| s > m0).min().unwrap_or(body.len());
            let region = &body[m1..stop.max(m1)];
            // no read but the uses below may find the copy: the next store is reached on every way on, or there is no
            // other read at all
            let mention = re(&format!(r"\b{l}\b"));
            let dies = if stop < body.len() {
                straight_path(body, m1, stop) && re(r"\b(?:break|continue|goto|return)\b").search(region, 0).is_none()
            } else {
                finditer(&mention, body, 0, m0).iter().all(|h| {
                    let at = h[0].unwrap();
                    let after = lstrip(&body[h[1].unwrap()..]);
                    let stored = after.first() == Some(&'=') && after.get(1) != Some(&'=');
                    let declared = re(r"\b(?!return\b)[A-Za-z_]\w*[\s*]+\Z").search(&body[..at], 0).is_some();
                    stored || declared
                })
            };
            if !dies {
                ok = false;
                break;
            }
            let uses = finditer(&re(&format!(r"\b{l}\b")), region, 0, region.len());
            if uses.is_empty() {
                ok = false;
                break;
            }
            // the copied value is one name, unchanged up to each read
            let value = strip(group(body, m, 1));
            let simple = re(r"(?:\(\s*[\w\s]+\**\s*\)\s*)*([A-Za-z_]\w*|\d+)\Z");
            let Some(x) = simple.match_at(value, 0) else {
                ok = false;
                break;
            };
            let x = st(group(value, &x, 1));
            let written = re(&format!(r"(?<![\w.>]){x}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{x}\b|(?<!(?&))(?&)\s*{x}\b"));
            let declared = re(&format!(r"\b(?!return\b)[A-Za-z_]\w*[\s*]+{x}\s*[;,)=]"));
            let local_value = x.starts_with(|c: char| c.is_ascii_digit()) || declared.search(&clean[..part.end], 0).is_some();
            let held = uses.iter().all(|u| {
                let at = m1 + u[0].unwrap();
                let before = &body[m1..at];
                let done = before.iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1);
                straight_path(body, m1, at) && written.search(before, 0).is_none()
                    && (local_value || re(r"\b(?!(?:if|while|for|switch|sizeof)\b)[A-Za-z_]\w*\s*\(").search(&before[..done], 0).is_none())
            });
            if !held {
                ok = false;
                break;
            }
            let wrapped = {
                let mut w = cs("(");
                w.extend_from_slice(strip(group(body, m, 1)));
                w.push(')');
                w
            };
            for u in &uses {
                let (u0, u1) = span(u, 0);
                let b = rstrip(&region[..u0]).last().copied();
                let a = lstrip(&region[u1..]).first().copied();
                if b.map_or(false, |c| !"(,".contains(c)) || a.map_or(false, |c| !"),".contains(c)) {
                    ok = false;
                    break;
                }
                edits.push((base + m1 + u0, base + m1 + u1, wrapped.clone()));
            }
            if !ok {
                break;
            }
            edits.push((base + m0, base + m1, vec![]));
        }
        if ok && !edits.is_empty() {
            result.push((FAMILY_TEMP, edit(source, &edits)));
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(&'static str, Text)> {
    let mut r = alias_variants(source, name);
    r.extend(temp_variants(source, name));
    r.truncate(limit);
    r
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{int, text};
    match name {
        "loop_param_reuse_repairs.alias_variants" => Some(encode(&alias_variants(&text(a[0]), &text(a[1])))),
        "loop_param_reuse_repairs.temp_variants" => Some(encode(&temp_variants(&text(a[0]), &text(a[1])))),
        "loop_param_reuse_repairs.variants" => {
            let limit = a.get(2).map_or(8, |l| int(l).max(0) as usize);
            Some(encode(&variants(&text(a[0]), &text(a[1]), limit)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_global_store_and_a_later_read_stay() {
        let global = "void f(s32 a) {\n    D = a;\n    g(D);\n    D = 0;\n    g(D);\n}\n";
        assert!(temp_variants(&cs(global), &cs("f")).is_empty());
        let local = "void f(s32 a) {\n    s32 t;\n    t = a;\n    g(t);\n    t = 0;\n    g(t);\n}\n";
        assert_eq!(temp_variants(&cs(local), &cs("f")).len(), 1);
        assert!(temp_variants(&cs(&local.replace("t = a;", "if (a) {\n        t = a;\n    }")), &cs("f")).is_empty());
        assert!(temp_variants(&cs(&local.replace("    g(t);\n    t = 0;", "    a = 1;\n    g(t);\n    t = 0;")), &cs("f")).is_empty());
    }
}
