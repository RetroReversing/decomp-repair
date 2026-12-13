//! residual_source_repairs.py: small C hypotheses for measured branch, allocation and frame residuals.
//! Public Python-named functions: `address_order`, `zero_exit`, `call_lifetimes`, `entry_lifetimes`, `frame_address`,
//! `buffer_preparation`, `duplicate_call_setup`, `forward_second_pointer`; each answers `[(family, text)]`.
//! `entry_lifetimes` builds a pattern from the function name unescaped, as Python does: a name with a character that is
//! not a word character answers `Err` (Python would raise or read it as a pattern), handed back as `"ni"`.
use super::cs;
use super::csource::find;
use super::integer_repair_support::{edit, split_args, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{lstrip, strip};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const ADDRESS: &str = "residual_address_order";
const BRANCH: &str = "residual_zero_exit";
const CALL: &str = "residual_call_lifetime";
const ENTRY: &str = "residual_entry_lifetimes";
const FRAME: &str = "residual_frame_address";
type Out = Vec<(String, Text)>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
/// The pattern with `$ID` and `$NUM` filled first, then each `$X` part (an identifier) replaced.
fn fill(s: &str, parts: &[(&str, &str)]) -> String {
    let mut p = s.replace("$ID", IDENT).replace("$NUM", NUMBER);
    for (k, v) in parts {
        p = p.replace(k, v);
    }
    p
}
fn pt(s: &str, parts: &[(&str, &str)]) -> Regex {
    re(&fill(s, parts))
}
fn pt_m(s: &str, parts: &[(&str, &str)]) -> Regex {
    re_m(&fill(s, parts))
}
fn full(s: &str, parts: &[(&str, &str)]) -> Regex {
    re(&format!("(?:{})\\Z", fill(s, parts)))
}
fn gt(t: &[char], m: &Caps, k: usize) -> Text {
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}
fn span(m: &Caps, k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sj(a: &[char], b: &[char]) -> Text {
    join(&[a, b])
}
fn count(r: &Regex, t: &[char]) -> usize {
    r.find_all(t).len()
}
fn contains(hay: &[char], needle: &str) -> bool {
    let n = cs(needle);
    hay.windows(n.len()).any(|w| w == &n[..])
}

/// `part_for(source, name, header)`.
pub fn part_for(source: &[char], name: &[char], header: &[char]) -> Option<View> {
    if source.len() + header.len() > 100000 {
        return None;
    }
    let part = view(source, name)?;
    if re(r"\b(?:class|template|asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some() {
        return None;
    }
    if re_m(r"^\s*#|/\*|//").search(slice(source, part.opening + 1, part.end), 0).is_some() {
        return None;
    }
    Some(part)
}

fn hdr_src(header: &[char], source: &[char]) -> Text {
    join(&[header, &cs("\n"), source])
}

/// `address_order`.
pub fn address_order(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let body = part.body();
    let narrow: Vec<Text> = re(&format!(r"\b(?:u8|u16|unsigned\s+(?:char|short))\s+({IDENT})\s*;"))
        .find_all(body)
        .iter()
        .map(|m| gt(body, m, 1))
        .collect();
    let r = re(&format!(r"\(\s*({IDENT})\s*\+\s*\(\s*({IDENT})\s*\*\s*([248])\s*\)\s*\)"));
    let sites: Vec<Caps> = finditer(&r, &part.clean, part.opening + 1, part.clean.len())
        .into_iter()
        .filter(|m| m[1].unwrap() < part.end && narrow.contains(&gt(&part.clean, m, 2)))
        .collect();
    let macros_text = hdr_src(header, source);
    let macros: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&macros_text).iter().map(|m| gt(&macros_text, m, 1)).collect();
    let clean = &part.clean;
    sites
        .iter()
        .filter(|m| ![gt(clean, m, 1), gt(clean, m, 2), cs("u8"), cs("u16")].iter().any(|x| macros.contains(x)))
        .take(3)
        .map(|m| {
            let text = cs(&format!("({} - (-({} * {})))", st(&gt(clean, m, 1)), st(&gt(clean, m, 2)), st(&gt(clean, m, 3))));
            (ADDRESS.to_string(), edit(source, &[(m[0].unwrap(), m[1].unwrap(), text)]))
        })
        .collect()
}

/// `zero_exit`.
pub fn zero_exit(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let region = slice(&part.clean, part.opening + 1, part.end);
    let r = pt(
        r"if\s*\(\s*(?P<index>$ID)\s*!=\s*(?P<value>$NUM)\s*\)\s*\{\s*return\s+0\s*;\s*\}\s*(?P<flag>$ID)\s*=(?!=)\s*(?P<expr>[^;{}]+);\s*(?P<label>$ID)\s*:\s*return\s+[^;{}]+;\s*\}",
        &[],
    );
    let Some(hit) = r.search(region, 0) else { return vec![] };
    let n = |k: &str| super::wave10_p_util::gn(region, &hit, &r, k);
    let (flag, idx, val, label) = (st(&n("flag")), st(&n("index")), st(&n("value")), st(&n("label")));
    let body = part.body();
    let hs = hdr_src(header, source);
    let ctx = [("$F", flag.as_str()), ("$X", idx.as_str())];
    if count(&pt(r"\b(?:s32|u32|int|unsigned)\s+$F\s*;", &ctx), body) != 1
        || pt(r"(?&)\s*$F\b|\b(?:volatile|static|extern)\b[^;{}]*\b$F\b", &ctx).search(body, 0).is_some()
        || pt_m(r"^\s*#\s*define\s+(?:$F|$X)\b", &ctx).search(&hs, 0).is_some()
    {
        return vec![];
    }
    let label_start = super::wave10_p_util::gspan(&hit, &r, "label").unwrap().0;
    let old = &region[label_start..hit[1].unwrap()];
    let tail = full(
        r"$L\s*:\s*return\s*\(*\s*$F\s*\)*\s*\?\s*\(*\s*1\s*\)*\s*:\s*\(*\s*0\s*\)*\s*;\s*\}",
        &[("$L", &label), ("$F", &flag)],
    );
    if tail.match_at(old, 0).is_none() {
        return vec![];
    }
    let (es, ee) = super::wave10_p_util::gspan(&hit, &r, "expr").unwrap();
    let expr = st(&source[part.opening + 1 + es..part.opening + 1 + ee]);
    let begin = part.opening + 1 + hit[0].unwrap();
    let end = part.opening + 1 + label_start;
    let positive = format!("if ({idx} == {val}) {{ {flag} = {expr}; }} else {{ {flag} = 0; }}\n");
    let shared = format!("if ({idx} != {val}) {{ {flag} = 0; goto {label}; }}\n{flag} = {expr};\n");
    [positive, shared].iter().map(|c| (BRANCH.to_string(), edit(source, &[(begin, end, cs(c))]))).collect()
}

/// `call_lifetimes`.
pub fn call_lifetimes(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let both = join(&[source, header]);
    if contains(&both, "__repair_call_value") || re(r"\bvolatile\b").search(&both, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut result: Out = vec![];
    let outer_re = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*\("));
    let nested_full = super::wave10_p_util::fm(&format!(r"\s*({IDENT})\s*\(.+\)\s*"), crate::pyre::DOTALL);
    let simple = full(r"\s*(?:$ID|$NUM)\s*", &[]);
    let ident_full = full(r"$ID", &[]);
    let fstart = find(source, name).unwrap().0;
    let hay = join(&[slice(clean, 0, part.opening), &cs("\n"), header]);
    for outer in finditer(&outer_re, clean, part.opening + 1, part.end) {
        let (o_end, o_name) = (outer[1].unwrap(), outer[2].unwrap());
        let Some(stop) = close_paren(clean, o_end - 1) else { continue };
        if re(r"\s*;").match_at(slice_from(clean, stop), 0).is_none() {
            continue;
        }
        let args = slice(clean, o_end, stop - 1).to_vec();
        let spans = split_args(&args);
        for (i, &(a, b)) in spans.iter().enumerate() {
            let Some(nested) = nested_full.match_at(&args[a..b], 0) else { continue };
            let nested_name = st(&gt(&args[a..b], &nested, 1));
            let others_ok = spans.iter().enumerate().filter(|(j, _)| *j != i).all(|(_, &(c, d))| simple.match_at(&args[c..d], 0).is_some());
            if !others_ok {
                continue;
            }
            let tr = pt(r"\b($ID)\s*\*\s*$Q\s*\([^;{}]*\)\s*;", &[("$Q", nested_name.as_str())]);
            let mut types: Vec<Text> = vec![];
            for m in tr.find_all(&hay) {
                let t = gt(&hay, &m, 1);
                if !types.contains(&t) {
                    types.push(t);
                }
            }
            if types.len() != 1 {
                continue;
            }
            let other_names: Vec<Text> = spans
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, &(c, d))| strip(&args[c..d]).to_vec())
                .filter(|t| ident_full.match_at(t, 0).is_some())
                .collect();
            let prefix = slice(clean, 0, o_name).to_vec();
            let pre_hdr = join(&[&prefix, &cs("\n"), header]);
            let mut skip = false;
            for arg in &other_names {
                let an = st(arg);
                let pr = [("$A", an.as_str())];
                let in_nested = pt(r"\b$A\b", &pr).search(&args[a..b], 0).is_some();
                let taken = pt(r"(?&)\s*$A\b", &pr).search(part.body(), 0).is_some();
                let declared = pt(r"\bextern\s+$ID\s+$A\s*\[", &pr).search(&pre_hdr, 0).is_some()
                    || pt(r"\b$ID\s*\*?\s*$A\s*(?:[,);\[])", &pr).search(slice_from(&prefix, fstart), 0).is_some();
                if in_nested || taken || !declared {
                    skip = true;
                    break;
                }
            }
            if skip {
                continue;
            }
            let start = o_name;
            let value = strip(slice(source, o_end + a, o_end + b)).to_vec();
            let end = stop + re(r"\s*;").match_at(slice_from(clean, stop), 0).unwrap()[1].unwrap();
            let decl = cs(&format!("{{ {} *__repair_call_value = {};\n", st(&types[0]), st(&value)));
            result.push((
                CALL.to_string(),
                edit(source, &[(start, start, decl), (o_end + a, o_end + b, cs(" __repair_call_value")), (end, end, cs(" }"))]),
            ));
            if result.len() == 3 {
                return result;
            }
        }
    }
    result
}

/// `entry_lifetimes`.
pub fn entry_lifetimes(source: &[char], name: &[char], header: &[char]) -> Result<Out, ()> {
    let Some(part) = part_for(source, name, header) else { return Ok(vec![]) };
    let both = join(&[source, header]);
    if contains(&both, "__repair_entry_") {
        return Ok(vec![]);
    }
    if !name.iter().all(|&c| c.is_alphanumeric() || c == '_') {
        return Err(());
    }
    let start = find(source, name).unwrap().0;
    let sig_text = slice(&part.clean, start, part.opening);
    let sig = pt(r"\b$M\s*\(([^()]*)\)\s*$", &[("$M", &st(name))]);
    let Some(signature) = sig.search(sig_text, 0) else { return Ok(vec![]) };
    let inner = gt(sig_text, &signature, 1);
    let ptr_re = full(r"\s*($ID\s*\*)\s*($ID)\s*", &[]);
    let mut pointers: Vec<(Text, Text)> = vec![];
    for (a, b) in split_args(&inner) {
        if let Some(m) = ptr_re.match_at(&inner[a..b], 0) {
            pointers.push((gt(&inner[a..b], &m, 1), gt(&inner[a..b], &m, 2)));
        }
    }
    if pointers.len() != 3 {
        return Ok(vec![]);
    }
    let pointers: Vec<(Text, Text)> = pointers[1..].to_vec();
    let body = part.body();
    for (_, ptr) in &pointers {
        let p = st(ptr);
        let r = pt(
            r"(?:[.&]|->)\s*$P\b|\b$P\s*(?:[+\-*/]?=(?!=)|\+\+|--)|\b$ID\s*\*\s*$P\b",
            &[("$P", p.as_str())],
        );
        if r.search(body, 0).is_some() {
            return Ok(vec![]);
        }
    }
    let region = slice(&part.clean, part.opening, part.end);
    let fr = re(&format!(r"(?<=[;{{}}])\s*{IDENT}\s*=\s*\*[^;]+;\s*(?={IDENT}\s*=)"));
    let Some(first) = fr.search(region, 0) else { return Ok(vec![]) };
    let mut at = part.opening + first[0].unwrap();
    while py_isspace(source[at]) {
        at += 1;
    }
    let mut result: Out = vec![];
    let orders: Vec<Vec<&(Text, Text)>> = if pointers.len() == 2 { vec![vec![&pointers[0], &pointers[1]], vec![&pointers[1], &pointers[0]]] } else { vec![] };
    for order in orders {
        // `names`: a dict keyed by the pointer's name
        let mut names: Vec<(Text, Text)> = vec![];
        for (_, p) in &order {
            let alias = cs(&format!("__repair_entry_{}", st(p)));
            match names.iter_mut().find(|(k, _)| k == p) {
                Some(slot) => slot.1 = alias,
                None => names.push((p.clone(), alias)),
            }
        }
        let mut declarations: Text = vec![];
        for (typ, p) in &order {
            let alias = &names.iter().find(|(k, _)| k == p).unwrap().1;
            declarations.extend(typ.iter());
            declarations.extend(alias.iter());
            declarations.extend(cs(" = "));
            declarations.extend(p.iter());
            declarations.extend(cs(";\n"));
        }
        let alt = names.iter().map(|(k, _)| st(k)).collect::<Vec<_>>().join("|");
        let r = re(&format!(r"\b(?:{alt})\b"));
        let mut edits: Vec<Edit> = vec![];
        for m in finditer(&r, &part.clean, at, part.end) {
            let word = gt(&part.clean, &m, 0);
            let alias = names.iter().find(|(k, _)| *k == word).unwrap().1.clone();
            edits.push((m[0].unwrap(), m[1].unwrap(), alias));
        }
        if names.iter().all(|(_, alias)| edits.iter().any(|e| e.2 == *alias)) {
            let mut all: Vec<Edit> = vec![(at, at, declarations)];
            all.extend(edits);
            result.push((ENTRY.to_string(), edit(source, &all)));
        }
    }
    Ok(result)
}

/// `frame_address`.
pub fn frame_address(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let mut out: Out = vec![];
    let decls = re(&format!(r"(?<=[;{{}}])\s*(?P<type>{IDENT})\s*\*\s*(?P<local>{IDENT})\s*;"));
    let body = part.body();
    let both = join(&[source, header]);
    let head_clean = join(&[header, &cs("\n"), slice(&part.clean, 0, part.opening)]);
    for decl in finditer(&decls, &part.clean, part.opening, part.end) {
        let local = st(&super::wave10_p_util::gn(&part.clean, &decl, &decls, "local"));
        let typ = super::wave10_p_util::gn(&part.clean, &decl, &decls, "type");
        let pl = [("$L", local.as_str())];
        let assignment = pt(
            r"\b$L\s*=\s*(\(\s*$ID\s*\*\s*\)\s*\(\s*\(\s*(?:u8|char)\s*\*\s*\)\s*&\s*($ID)\s*\+\s*($ID)\s*\))\s*;",
            &pl,
        )
        .search(body, 0);
        let store = pt(r"(?<=;)\s*\*\s*$L\s*=\s*($ID\s*\([^;{}]+\))\s*;", &pl).search(body, 0);
        let (Some(assignment), Some(store)) = (assignment, store) else { continue };
        if assignment[1].unwrap() > store[0].unwrap() {
            continue;
        }
        let offset = st(&gt(body, &assignment, 3));
        let po = [("$O", offset.as_str())];
        if count(&pt(r"\b(?:s32|u32|int|unsigned)\s+$O\s*;", &po), body) != 1 {
            continue;
        }
        let window = slice(body, assignment[1].unwrap(), store[1].unwrap());
        if count(&pt(r"\b$L\b", &pl), body) != 3
            || pt(r"\b$O\s*(?:[-+*/]?=(?!=)|\+\+|--)|&\s*$O\b", &po).search(window, 0).is_some()
            || pt(r"(?&)\s*$O\b", &po).search(body, 0).is_some()
            || contains(&both, "__repair_frame_result")
        {
            continue;
        }
        let call_text = gt(body, &store, 1);
        let call = re(IDENT).match_at(&call_text, 0).map(|m| gt(&call_text, &m, 0)).unwrap();
        let (typ_s, call_s) = (st(&typ), st(&call));
        let pc = [("$T", typ_s.as_str()), ("$C", call_s.as_str())];
        if pt(r"\b$T\s+$C\s*\(", &pc).search(&head_clean, 0).is_none() {
            continue;
        }
        let start = part.opening + 1;
        let mut addresses: Vec<Text> = vec![gt(body, &assignment, 1)];
        let terms = pt(r"\b$O\s*=\s*($ID)\s*\*\s*($NUM)\s*;", &po).find_all(slice(body, 0, assignment[0].unwrap()));
        if terms.len() == 1 {
            let root = st(&gt(body, &terms[0], 1));
            let pr = [("$R", root.as_str())];
            let win = slice(body, terms[0][1].unwrap(), store[1].unwrap());
            let changed = pt(r"(?&)\s*$R\b|\b$R\s*(?:[-+*/]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*$R\b", &pr);
            if count(&pt(r"\b(?:s32|u32|int|unsigned)\s+$R\s*;", &pr), body) == 1
                && changed.search(win, 0).is_none()
                && pt(r"(?&)\s*$R\b", &pr).search(body, 0).is_none()
            {
                let first = gt(body, &assignment, 1);
                let repl = cs(&format!("({} * {})", root, st(&gt(body, &terms[0], 2))));
                let word = pt(r"\b$O\b", &po);
                addresses.insert(0, super::csource::sub(&word, &first, &repl));
            }
        }
        for address in &addresses {
            let (as_, ae) = (assignment[0].unwrap(), assignment[1].unwrap());
            let (ss, se) = (store[0].unwrap(), store[1].unwrap());
            let repl = cs(&format!(
                "\n{{ {} __repair_frame_result = {}; *({}) = __repair_frame_result; }}",
                st(&typ),
                st(&call_text),
                st(address)
            ));
            out.push((
                FRAME.to_string(),
                edit(source, &[(decl[0].unwrap(), decl[1].unwrap(), vec![]), (start + as_, start + ae, vec![]), (start + ss, start + se, repl)]),
            ));
        }
        if out.len() == 2 {
            break;
        }
    }
    out
}

/// `buffer_preparation`.
pub fn buffer_preparation(source: &[char], name: &[char], header: &[char]) -> Out {
    let local = "__repair_message_buffer";
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let both = join(&[source, header]);
    if contains(&both, local) {
        return vec![];
    }
    let r = pt(
        r"(?<=[;{}])\s*(?P<first>$ID)\s*\(\s*(?P<cast>\(\s*char\s*\*\s*\)\s*&\s*(?P<symbol>$ID))[^;{}]*;\s*(?P<second>$ID)\s*\([^;{}]*?\b$ID\b\s*,\s*(?P<address>(?&)\s*(?P=symbol))\s*,",
        &[],
    );
    let context = join(&[slice(&part.clean, 0, part.opening), &cs("\n"), header]);
    let clean = &part.clean;
    let n = |m: &Caps, k: &str| super::wave10_p_util::gn(clean, m, &r, k);
    let sp = |m: &Caps, k: &str| super::wave10_p_util::gspan(m, &r, k).unwrap();
    let mut out: Out = vec![];
    for hit in finditer(&r, clean, part.opening + 1, part.end) {
        let symbol = st(&n(&hit, "symbol"));
        let ps = [("$S", symbol.as_str())];
        if n(&hit, "first") == n(&hit, "second") || pt(r"\bextern\s+$ID\s+$S\s*;", &ps).search(&context, 0).is_none() {
            continue;
        }
        if pt(r"\b$ID\s+$S\b", &ps).search(part.body(), 0).is_some() {
            continue;
        }
        let second_start = sp(&hit, "second").0;
        let paren = clean[second_start..].iter().position(|&c| c == '(').map(|p| p + second_start);
        let Some(second_end) = paren.and_then(|p| close_paren(clean, p)) else { continue };
        let Some(semi) = re(r"\s*;").match_at(slice_from(clean, second_end), 0) else { continue };
        let end = second_end + semi[1].unwrap();
        let first = sp(&hit, "first").0;
        let (cs_, ce) = sp(&hit, "cast");
        let (as_, ae) = sp(&hit, "address");
        let edits: Vec<Edit> = vec![
            (first, first, cs(&format!("{{ char *{local} = (char *)&{symbol};\n"))),
            (cs_, ce, cs(local)),
            (as_, ae, cs(&format!("(__typeof__(&{symbol})){local}"))),
            (end, end, cs(" }")),
        ];
        out.push(("residual_call_buffer".to_string(), edit(source, &edits)));
        if out.len() == 2 {
            break;
        }
    }
    out
}

/// `duplicate_call_setup`.
pub fn duplicate_call_setup(source: &[char], name: &[char], header: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let signature = slice(&part.clean, find(source, name).unwrap().0, part.opening);
    let ar = pt(r"\(\s*(?:s32|u32|int|unsigned\s+int)\s+($ID)\s*[,)]", &[]);
    let Some(arg) = ar.search(signature, 0) else { return vec![] };
    let arg = st(&gt(signature, &arg, 1));
    let pa = [("$A", arg.as_str())];
    if pt(r"\b$A\s*(?:[-+*/]?=(?!=)|\+\+|--)|&\s*$A\b|\b$ID\s+$A\s*;", &pa).search(part.body(), 0).is_some() {
        return vec![];
    }
    let r = pt(
        r"\belse\s*\{(?P<setup>(?:\s*$ID\s*=(?!=)\s*[^;{}]+;){2,5})\s*(?=do\s*\{\s*$ID\s*\()",
        &[],
    );
    let call = pt(r"=\s*$ID\s*\(", &[]);
    let mut out: Out = vec![];
    for hit in finditer(&r, &part.clean, part.opening + 1, part.end) {
        let (start, end) = super::wave10_p_util::gspan(&hit, &r, "setup").unwrap();
        let block = slice(source, start, end).to_vec();
        if call.search(&block, 0).is_none() {
            continue;
        }
        let b = st(&block);
        let text = cs(&format!("\nif ({arg}) {{{b}\n}} else {{{b}\n}}"));
        out.push((CALL.to_string(), edit(source, &[(start, end, text)])));
        if out.len() == 2 {
            break;
        }
    }
    out
}

/// `forward_second_pointer(source, name, header, callee)`.
pub fn forward_second_pointer(source: &[char], name: &[char], header: &[char], callee: &[char]) -> Out {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    if full(r"$ID", &[]).match_at(callee, 0).is_none() {
        return vec![];
    }
    let signature = slice(&part.clean, find(source, name).unwrap().0, part.opening);
    let args = re(r"\(([^()]*)\)\s*$").search(signature, 0);
    let (inner, params) = match &args {
        Some(m) => {
            let inner = gt(signature, m, 1);
            let p = split_args(&inner);
            (inner, p)
        }
        None => (vec![], vec![]),
    };
    if params.len() < 2 {
        return vec![];
    }
    let (a, b) = params[1];
    let Some(arg) = full(r"\s*($ID)\s*\*\s*($ID)\s*", &[]).match_at(&inner[a..b], 0) else { return vec![] };
    let c = st(callee);
    let pc = [("$C", c.as_str())];
    if pt(r"\b$C\b", &pc).search(header, 0).is_some() {
        return vec![];
    }
    let (typ, pointer) = (gt(&inner[a..b], &arg, 1), gt(&inner[a..b], &arg, 2));
    let proto = pt(r"\b(?:f32|float)\s+$C\s*\(\s*$ID\s*\*\s*(?:$ID)?\s*(?P<end>\))\s*;", &pc);
    let protos = proto.find_all(slice(&part.clean, 0, part.opening));
    if protos.len() != 1 || count(&pt(r"\b$C\b", &pc), part.body()) != 1 {
        return vec![];
    }
    let Some(call) = pt(r"\b$C\s*\(", &pc).search(part.body(), 0) else { return vec![] };
    let at = part.opening + call[1].unwrap();
    let Some(end) = close_paren(&part.clean, at) else { return vec![] };
    if split_args(slice(&part.clean, at + 1, end - 1)).len() != 1 {
        return vec![];
    }
    let declaration = super::wave10_p_util::gspan(&protos[0], &proto, "end").unwrap().0;
    vec![(
        ENTRY.to_string(),
        edit(
            source,
            &[
                (declaration, declaration, cs(&format!(", {} *", st(&typ)))),
                (end - 1, end - 1, cs(&format!(", {}", st(&pointer)))),
            ],
        ),
    )]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: Out| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "residual_source_repairs.address_order" => Some(out(address_order(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.zero_exit" => Some(out(zero_exit(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.call_lifetimes" => Some(out(call_lifetimes(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.entry_lifetimes" => Some(match entry_lifetimes(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(v) => out(v),
            Err(()) => "ni".to_string(),
        }),
        "residual_source_repairs.frame_address" => Some(out(frame_address(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.buffer_preparation" => Some(out(buffer_preparation(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.duplicate_call_setup" => Some(out(duplicate_call_setup(&text(a[0]), &text(a[1]), &text(a[2])))),
        "residual_source_repairs.forward_second_pointer" => {
            Some(out(forward_second_pointer(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))))
        }
        _ => None,
    }
}

