//! store_result_repairs.py: reuse an arithmetic operand after its last CFG use, without adding a conversion (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::integer_repair_support::{edit, view, Decl};
use super::local_flow::{Flow, TooDeep};
use super::pattern_repairs::{close, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, fullmatch, int0, strip};
use super::cs;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const FAMILY: &str = "store_result_reuse";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn decl_re() -> crate::pyre::Regex {
    re(&format!(
        r"\b(unsigned\s+int|signed\s+int|int|s32|u32)\s+({IDENT})\s*(?:=\s*([^;{{}}]+))?\s*;"
    ))
}

/// A `DECL` match: the flow's `Decl` plus the `initial` group.
struct D {
    decl: Decl,
    initial: Option<(usize, usize)>,
}

/// `signed_word(typ, context)`.
fn signed_word(typ: &[char], context: &[char]) -> bool {
    let t = st(typ);
    if t == "int" || t == "signed int" {
        return true;
    }
    if t != "s32" {
        return false;
    }
    let aliases = re(r"\btypedef\s+([^;{}]+)\s+s32\s*;").find_all(context);
    aliases.len() == 1 && {
        let a = strip(&context[aliases[0][2].unwrap()..aliases[0][3].unwrap()]);
        fullmatch(&[&cs(r"(?:signed\s+)?int")], 0, a).is_some()
    }
}

/// `initialized_before(flow)`; `None` stands for the empty dict that signals "no evidence".
fn initialized_before(flow: &Flow, decls: &[D]) -> BTreeMap<usize, BTreeSet<Text>> {
    let Some(entry) = flow.entry else { return BTreeMap::new() };
    let mut reachable: BTreeSet<usize> = BTreeSet::new();
    let mut pending = vec![entry];
    while let Some(index) = pending.pop() {
        if !reachable.insert(index) {
            continue;
        }
        pending.extend(flow.nodes[index].successors.iter().copied());
    }
    let mut parents: BTreeMap<usize, BTreeSet<usize>> = reachable.iter().map(|&i| (i, BTreeSet::new())).collect();
    for &i in &reachable {
        for &child in &flow.nodes[i].successors {
            parents.get_mut(&child).unwrap().insert(i);
        }
    }
    let mut before: BTreeMap<usize, BTreeSet<Text>> = reachable.iter().map(|&i| (i, flow.names.clone())).collect();
    let mut after = before.clone();
    let mut queue: VecDeque<usize> = reachable.iter().copied().collect();
    let mut queued: BTreeSet<usize> = reachable.clone();
    let mut work = 0usize;
    let assign = cs(&format!(r"\s*({IDENT})\s*=(?!=).*;\s*"));
    while let Some(i) = queue.pop_front() {
        queued.remove(&i);
        let node = &flow.nodes[i];
        let mut prior: BTreeSet<Text> = if parents[&i].is_empty() {
            BTreeSet::new()
        } else {
            let mut it = parents[&i].iter();
            let mut acc = after[it.next().unwrap()].clone();
            for p in it {
                acc = acc.intersection(&after[p]).cloned().collect();
            }
            acc
        };
        if Some(i) == flow.entry {
            prior = BTreeSet::new();
        }
        let mut defined: BTreeSet<Text> = BTreeSet::new();
        let text = &flow.part.clean[node.start..node.end];
        let assignment = fullmatch(&[&assign], crate::pyre::DOTALL, text);
        if node.uses.is_subset(&prior) {
            if let Some(a) = &assignment {
                let n = text[a[2].unwrap()..a[3].unwrap()].to_vec();
                if flow.names.contains(&n) {
                    defined.insert(n);
                }
            }
            for d in flow.locals.iter().filter(|d| node.start <= d.start && d.start < node.end) {
                if decls.iter().any(|x| x.decl.start == d.start && x.initial.is_some()) {
                    defined.insert(d.name(&flow.part).to_vec());
                }
            }
        }
        let mut result: BTreeSet<Text> = prior.difference(&node.defines).cloned().collect();
        result.extend(defined);
        before.insert(i, prior);
        if after[&i] != result {
            after.insert(i, result);
            for &child in &node.successors {
                if !queued.contains(&child) {
                    queue.push_back(child);
                    queued.insert(child);
                }
            }
        }
        work += 1 + parents[&i].len();
        if work > 65536 {
            return BTreeMap::new();
        }
    }
    before
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    if re(r"\b(?:asm|__asm__|setjmp|longjmp|sigsetjmp|_setjmp|volatile|restrict|_Atomic)\b").search(clean, 0).is_some() {
        return Ok(vec![]);
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    if re(&format!(
        r"\b(?:class|template|namespace|new|delete|throw|try|catch|decltype|auto|this)\b|\[\s*&|(?<=[;{{}}])\s*(?:{IDENT}\s+)+&"
    ))
    .search(clean, 0)
    .is_some()
    {
        return Ok(vec![]);
    }
    let Some(signature) = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(&clean[..part.opening], 0) else { return Ok(vec![]) };
    let sig_args: Text = clean[signature[2].unwrap()..signature[3].unwrap()].to_vec();
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(clean);
    let macros = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)")).find_all(&all);
    let macro_names: BTreeSet<Text> = macros.iter().map(|m| all[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if ["int", "signed", "s32"].iter().any(|n| macro_names.contains(&cs(n))) {
        return Ok(vec![]);
    }
    let body = part.body();
    let literal = r"\s*\(*\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\s*\)*\s*";
    let slot = format!(
        r"\s*\(\s*\*\s*\(\s*{IDENT}\s*\*\s*\*\s*\)\s*\(\s*{IDENT}\s*\+\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\)\s*\)\s*"
    );
    for m in &macros {
        let mname = &all[m[2].unwrap()..m[3].unwrap()];
        if re(&format!(r"\b{}\b", esc(mname))).search(body, 0).is_none() {
            continue;
        }
        let mbody = &all[m[6].unwrap()..m[7].unwrap()];
        if m[4].is_some() || fullmatch(&[&cs(&format!("{literal}|{slot}"))], 0, mbody).is_none() {
            return Ok(vec![]);
        }
        if fullmatch(&[&cs(&slot)], 0, mbody).is_some() {
            let b = re(&format!(r"({IDENT})\s*\+")).search(mbody, 0).unwrap();
            let base = mbody[b[2].unwrap()..b[3].unwrap()].to_vec();
            let t = re(&format!(r"\(\s*({IDENT})\s*\*\s*\*")).search(mbody, 0).unwrap();
            let typ = mbody[t[2].unwrap()..t[3].unwrap()].to_vec();
            let be = esc(&base);
            if macro_names.contains(&base)
                || macro_names.contains(&typ)
                || re(&format!(r"\b{be}\b")).search(body, 0).is_some()
                || re(&format!(r"\bextern\s+{IDENT}\s+{be}\s*\[\s*\]\s*;")).search(&context, 0).is_none()
                || re(&format!(r"\b{be}\b")).search(&sig_args, 0).is_some()
            {
                return Ok(vec![]);
            }
        }
    }
    let mut records: Vec<(usize, usize)> = vec![];
    for record in re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*\{{")).find_all(body) {
        let start = part.opening + record[1].unwrap();
        if let Some(end) = close(clean, start, '{', '}') {
            if end != 0 {
                records.push((start, end));
            }
        }
    }
    if re(r"\btypedef\b").search(body, 0).is_some()
        || re(&format!(r"\bfor\s*\(\s*{IDENT}\s+{IDENT}\b")).search(body, 0).is_some()
        || re(&format!(
            r"(?<=[;{{}}])\s*(?:{IDENT}\s+)+(?:\*\s*)*{IDENT}\s*(?=[=;,\[])[^;{{}}]*,"
        ))
        .search(&clean[part.opening..part.end], 0)
        .is_some()
    {
        return Ok(vec![]);
    }
    let mut declarations: Vec<D> = vec![];
    for m in finditer(&decl_re(), clean, part.opening + 1, part.end) {
        let ds = m[0].unwrap();
        if records.iter().any(|&(a, b)| a < ds && ds < b) || !matches!(rstrip(&clean[..ds]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let var = clean[m[4].unwrap()..m[5].unwrap()].to_vec();
        let ve = esc(&var);
        let shadows = re(&format!(r"(?<=[;{{}}])\s*(?:{IDENT}\s+)+(?:\*\s*)*{ve}\s*(?=[;=,\[])")).find_all(&clean[part.opening..part.end]).len();
        let initial = match (m[6], m[7]) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        if shadows != 1
            || macro_names.contains(&var)
            || re(&format!(r"\b{ve}\b")).search(&sig_args, 0).is_some()
            || initial.map_or(false, |(a, b)| re(&format!(r"\b{ve}\b")).search(&clean[a..b], 0).is_some())
            || re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{ve}\b")).search(body, 0).is_some()
        {
            continue;
        }
        declarations.push(D {
            decl: Decl { start: ds, end: m[1].unwrap(), type_span: (m[2].unwrap(), m[3].unwrap()), name_span: (m[4].unwrap(), m[5].unwrap()) },
            initial,
        });
    }
    let plain: Vec<Decl> = declarations.iter().map(|d| d.decl.clone()).collect();
    let flow = match Flow::build(part.clone(), &plain) {
        Ok(Some(f)) => f,
        Ok(None) => return Ok(vec![]),
        Err(TooDeep) => return Err(Bail),
    };
    let before = initialized_before(&flow, &declarations);
    let mut types: Vec<(Text, &Decl)> = vec![];
    for d in &declarations {
        if signed_word(d.decl.type_(&part), &context) {
            let n = d.decl.name(&part).to_vec();
            match types.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = &d.decl,
                None => types.push((n, &d.decl)),
            }
        }
    }
    let ty = |n: &[char]| types.iter().find(|(k, _)| k == n).map(|(_, d)| *d);
    let tokens_re = re(&format!(r"{IDENT}|0[xX][0-9a-fA-F]+|[0-9]+|[()+-]"));
    let ws = re(r"\s+");
    let rhs_pat = cs(&format!(r"\s*{IDENT}\s*(?:->|\.)\s*{IDENT}\s*=(?!=)\s*([^;]+);\s*"));
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (index, node) in flow.nodes.iter().enumerate() {
        if !before.contains_key(&index) || !matches!(rstrip(&clean[..node.start]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let text = &clean[node.start..node.end];
        let Some(hit) = fullmatch(&[&rhs_pat], 0, text) else { continue };
        let rhs = &text[hit[2].unwrap()..hit[3].unwrap()];
        let tokens: Vec<Text> = tokens_re.find_all(rhs).iter().map(|m| rhs[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let joined: Text = tokens.iter().flatten().copied().collect();
        let squeezed: Text = {
            let mut o = vec![];
            let mut last = 0;
            for m in ws.find_all(rhs) {
                o.extend_from_slice(&rhs[last..m[0].unwrap()]);
                last = m[1].unwrap();
            }
            o.extend_from_slice(&rhs[last..]);
            o
        };
        if joined != squeezed || re(r"[+-]").search(rhs, 0).is_none() || re(r"\+\+|--").search(rhs, 0).is_some() {
            continue;
        }
        let operands: Vec<&Text> = tokens.iter().filter(|t| fullmatch(&[&cs(IDENT)], 0, t).is_some()).collect();
        if operands.is_empty() || !operands.iter().all(|o| ty(o).is_some()) || !operands.iter().all(|o| before[&index].contains(*o)) {
            continue;
        }
        let bad_number = tokens.iter().any(|t| {
            if !t[0].is_ascii_digit() && !(t[0].is_numeric()) {
                return false;
            }
            if t.len() > 1 && t[0] == '0' && t[1] != 'x' && t[1] != 'X' {
                return true;
            }
            match int0(t) {
                Ok(Some(v)) => v > 0x7fffffff,
                Ok(None) => true,
                Err(()) => true,
            }
        });
        if bad_number {
            continue;
        }
        let here = block_path(&part, node.start);
        let scope_bad = operands.iter().any(|v| {
            let d = ty(v).unwrap();
            let sp = block_path(&part, d.start);
            d.end > node.start || here[..sp.len().min(here.len())] != sp[..]
        });
        if scope_bad {
            continue;
        }
        for var in dedup(operands.iter().map(|v| (*v).clone()).collect()) {
            let d = ty(&var).unwrap();
            let scope = block_path(&part, d.start);
            if d.end > node.start
                || here[..scope.len().min(here.len())] != scope[..]
                || node.successors.iter().any(|&n| flow.nodes[n].live.contains(&var))
            {
                continue;
            }
            let (start, end) = (node.start + hit[2].unwrap(), node.start + hit[3].unwrap());
            let mut r = cs("(");
            r.extend_from_slice(&var);
            r.extend(cs(" = "));
            r.extend_from_slice(&source[start..end]);
            r.push(')');
            let edits: Vec<Edit> = vec![(start, end, r)];
            out.push((FAMILY, edit(source, &edits)));
            if out.len() == LIMIT {
                return Ok(out);
            }
        }
    }
    Ok(dedup(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "store_result_repairs.variants" => {
            if a.get(2) == Some(&"none") {
                return Some("ni".to_string());
            }
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            })
        }
        _ => Some("ni".to_string()),
    }
}
