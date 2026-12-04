//! byte_increment_repairs.py: discarded unsigned byte increments with a bounded CFG (`variants(source, name, header='', arch=None)`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::csource::blank;
use super::integer_abi::{self, ARCHES};
use super::integer_repair_support::{edit, locals_for, view, Decl, View};
use super::local_flow::{Flow, TooDeep};
use super::pattern_repairs::{close, py_int, re, re_m};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip as pystrip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const FAMILY: &str = "unsigned_byte_increment";
const MAX_NODES: usize = 256;

fn type_pat() -> String {
    format!(r"{IDENT}(?:\s+{IDENT})*")
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

pub fn number(text: &[char]) -> Option<i128> {
    let mut e = text.len();
    while e > 0 && "uUlL".contains(text[e - 1]) {
        e -= 1;
    }
    let t = &text[..e];
    let lower: Text = t.iter().map(|c| c.to_ascii_lowercase()).collect();
    if lower.starts_with(&['0', 'x']) {
        py_int(t, 16)
    } else if t.len() > 1 && t[0] == '0' {
        py_int(t, 8)
    } else {
        py_int(t, 10)
    }
}

/// `strip(text)`: stripped, with whole-text parentheses removed.
pub fn unwrap(text: &[char]) -> Text {
    let mut t = pystrip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = pystrip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

pub fn cast(text: &[char]) -> Option<(Text, Text)> {
    let text = unwrap(text);
    if text.first() != Some(&'(') {
        return None;
    }
    let end = close(&text, 0, '(', ')')?;
    if end < text.len() {
        let inner = pystrip(&text[1..end - 1]);
        if fullmatch(&[&cs(&format!(r"{}\s*\*?", type_pat()))], 0, inner).is_some() {
            return Some((inner.to_vec(), unwrap(&text[end..])));
        }
    }
    None
}

pub fn binary(text: &[char], operators: &[&str]) -> Option<(Text, Text, Text)> {
    let mut pos = 0;
    while pos < text.len() {
        if text[pos] == '(' || text[pos] == '[' {
            let stop = close(text, pos, text[pos], if text[pos] == '(' { ')' } else { ']' })?;
            pos = stop;
            continue;
        }
        for op in operators {
            let o = cs(op);
            if text[pos..].starts_with(&o) && !pystrip(&text[..pos]).is_empty() && !pystrip(&text[pos + o.len()..]).is_empty() {
                return Some((text[..pos].to_vec(), o.clone(), text[pos + o.len()..].to_vec()));
            }
        }
        pos += 1;
    }
    None
}

type Width = (u32, bool);
fn byte(w: Option<Width>) -> bool {
    matches!(w, Some((8, _)))
}

struct Reads<'a> {
    part: &'a View,
    context: Text,
    arch: Text,
    scalars: Vec<(Text, Text)>,
    params: Text,
}

type Address = (Text, i128, bool);

impl<'a> Reads<'a> {
    fn new(part: &'a View, context: Text, arch: Text, declarations: &[Decl]) -> Reads<'a> {
        let mut r = Reads { part, context, arch, scalars: vec![], params: vec![] };
        for d in declarations {
            r.set(d.name(part).to_vec(), d.type_(part).to_vec());
        }
        let head = &part.clean[..part.opening];
        if let Some(sig) = re(&format!(r"\b{IDENT}\s*\(([^{{}};]*)\)\s*$")).search(head, 0) {
            r.params = super::pattern_repairs::group(head, &sig, 1).to_vec();
        }
        let params = r.params.clone();
        let body = part.body();
        for param in params.split(|&c| c == ',') {
            if let Some(m) = fullmatch(&[&cs(&format!(r"\s*({})\s+({IDENT})\s*", type_pat()))], 0, param) {
                let (ty, nm) = (super::pattern_repairs::group(param, &m, 1).to_vec(), super::pattern_repairs::group(param, &m, 2).to_vec());
                let e = esc(&nm);
                if r.scalar(&ty).is_some()
                    && re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{e}\b")).search(body, 0).is_none()
                    && re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){e}\s*(?=[;=,\[])")).search(body, 0).is_none()
                {
                    r.set(nm, ty);
                }
            }
        }
        r
    }

    fn set(&mut self, k: Text, v: Text) {
        match self.scalars.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.1 = v,
            None => self.scalars.push((k, v)),
        }
    }

    fn lookup(&self, k: &[char]) -> Option<&Text> {
        self.scalars.iter().find(|e| e.0[..] == *k).map(|e| &e.1)
    }

    fn scalar(&self, spelling: &[char]) -> Option<Width> {
        integer_abi::scalar(spelling, &self.context, Some(&self.arch), &[])
    }

    fn root(&self, name: &[char]) -> Option<Text> {
        let e = esc(name);
        if re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*){e}\b")).search(self.part.body(), 0).is_some()
            || re(&format!(r"(?<!&)&(?!&)\s*(?:\(\s*)*{e}\b")).search(self.part.body(), 0).is_some()
        {
            return None;
        }
        let mut declarations: Vec<Text> = vec![];
        let ctx = &self.context;
        for m in re(&format!(r"\b((?:{IDENT}\s+)*{IDENT}\s*\*+\s*(?:volatile\s+|const\s+|_Atomic\s+)*){e}\s*(?=[;,)=])")).find_all(ctx) {
            declarations.push(ctx[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
        for m in re(&format!(r"\b((?:{IDENT}\s+)*{IDENT}\s*\*+\s*){e}\s*$")).find_all(&self.params) {
            declarations.push(self.params[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
        let mut types: Vec<Text> = vec![];
        for decl in declarations {
            let stripped = pystrip(&decl).to_vec();
            let typ = super::csource::sub(&re(r"^extern\s+"), &stripped, &[]);
            let Some(m) = fullmatch(&[&cs(&format!(r"({})\s*\*", type_pat()))], 0, &typ) else { return None };
            if re(r"\b(?:volatile|const|_Atomic)\b").search(&typ, 0).is_some() {
                return None;
            }
            let pointee = pystrip(super::pattern_repairs::group(&typ, &m, 1)).to_vec();
            let known = pointee == cs("void") || pointee == cs("char");
            if !known && self.scalar(&pointee).is_none() && self.record(&pointee).map_or(true, |b| b.is_empty()) {
                return None;
            }
            types.push(pointee);
        }
        if re(&format!(r"\b{IDENT}\s+{e}\s*(?=[;=,\[)])")).search(ctx, 0).is_some() {
            return None;
        }
        if types.is_empty() || types.iter().any(|t| *t != types[0]) {
            return None;
        }
        Some(types[0].clone())
    }

    fn record(&self, typ: &[char]) -> Option<Text> {
        let e = esc(typ);
        if re_m(&format!(r"^\s*#\s*define\s+{e}\b")).search(&self.context, 0).is_some() {
            return None;
        }
        let bodies: Vec<Text> = re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{e}\s*;"))
            .find_all(&self.context)
            .iter()
            .map(|m| self.context[m[2].unwrap()..m[3].unwrap()].to_vec())
            .collect();
        if bodies.len() == 1 && re(r"\b(?:volatile|_Atomic)\b").search(&bodies[0], 0).is_none() {
            Some(bodies[0].clone())
        } else {
            None
        }
    }

    fn address(&self, text: &[char]) -> Option<Address> {
        let text = unwrap(text);
        if let Some((left, _, right)) = binary(&text, &["+"]) {
            let base = self.address(&left)?;
            let right = unwrap(&right);
            if !base.2 || fullmatch(&[&cs(NUMBER)], 0, &right).is_none() {
                return None;
            }
            let offset = number(&right)?;
            return Some((base.0, base.1 + offset, true));
        }
        if let Some((typ, value)) = cast(&text) {
            if typ.last() != Some(&'*') {
                return None;
            }
            let pointee = pystrip(&typ[..typ.len() - 1]).to_vec();
            let width = self.scalar(&pointee);
            if pointee != cs("char") && !byte(width) {
                return None;
            }
            let base = self.address(&value)?;
            return Some((base.0, base.1, true));
        }
        if fullmatch(&[&cs(IDENT)], 0, &text).is_some() {
            if let Some(typ) = self.root(&text) {
                let width = self.scalar(&typ);
                return Some((text, 0, typ == cs("char") || byte(width)));
            }
        }
        None
    }

    fn load(&self, text: &[char]) -> Option<(Width, (Text, i128))> {
        let text = unwrap(text);
        if text.first() == Some(&'*') {
            if let Some((typ, value)) = cast(&text[1..]) {
                if typ.last() == Some(&'*') {
                    let width = self.scalar(pystrip(&typ[..typ.len() - 1]));
                    let base = self.address(&value);
                    if let (Some(w), Some(b)) = (width, base) {
                        return Some((w, (b.0, b.1)));
                    }
                }
            }
        }
        for start in 0..text.len() {
            if text[start] != '[' {
                continue;
            }
            if close(&text, start, '[', ']') != Some(text.len()) {
                continue;
            }
            let index = unwrap(&text[start + 1..text.len() - 1]);
            let Some(base) = self.address(&text[..start]) else { continue };
            if !base.2 || fullmatch(&[&cs(NUMBER)], 0, &index).is_none() {
                continue;
            }
            let typ: Option<Text> = match cast(&text[..start]) {
                Some((t, _)) => Some(pystrip(&t[..t.len() - 1]).to_vec()),
                None => self.root(&unwrap(&text[..start])),
            };
            let width = match &typ {
                Some(t) if !t.is_empty() => self.scalar(t),
                _ => None,
            };
            if byte(width) {
                if let Some(offset) = number(&index) {
                    return Some((width.unwrap(), (base.0, base.1 + offset)));
                }
            }
        }
        None
    }

    fn expression(&self, text: &[char], depth: usize) -> bool {
        if depth > 24 {
            return false;
        }
        let text = unwrap(text);
        if fullmatch(&[&cs(NUMBER)], 0, &text).is_some() {
            return true;
        }
        if fullmatch(&[&cs(IDENT)], 0, &text).is_some() {
            return self.lookup(&text).map_or(false, |t| self.scalar(t).is_some());
        }
        if self.load(&text).is_some() {
            return true;
        }
        if let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*->\s*({IDENT})"))], 0, &text) {
            let (base, field) = (super::pattern_repairs::group(&text, &m, 1), super::pattern_repairs::group(&text, &m, 2));
            let body = self.root(base).and_then(|t| if t.is_empty() { None } else { self.record(&t) }).unwrap_or_default();
            let fields: Vec<Text> = re(&format!(r"(?:^|;)\s*({})\s+{}\s*;", type_pat(), esc(field))).find_all(&body).iter().map(|f| body[f[2].unwrap()..f[3].unwrap()].to_vec()).collect();
            return fields.len() == 1 && self.scalar(&fields[0]).is_some();
        }
        if let Some((ty, inner)) = cast(&text) {
            if self.scalar(&ty).is_some() {
                return self.expression(&inner, depth + 1);
            }
        }
        for operators in [&["||"][..], &["&&"], &[">=", "<=", "==", "!=", ">", "<"], &["+", "-"]] {
            if let Some((l, _, r)) = binary(&text, operators) {
                return self.expression(&l, depth + 1) && self.expression(&r, depth + 1);
            }
        }
        false
    }
}

fn reachable(flow: &Flow, start: Option<usize>, blocked: Option<usize>) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    let mut pending = vec![start];
    while let Some(index) = pending.pop() {
        let Some(index) = index else { continue };
        if Some(index) == blocked || seen.contains(&index) {
            continue;
        }
        seen.insert(index);
        pending.extend(flow.nodes[index].successors.iter().map(|&s| Some(s)));
    }
    seen
}

fn cycle(flow: &Flow, index: usize, visiting: &mut BTreeSet<usize>, done: &mut BTreeSet<usize>) -> bool {
    if visiting.contains(&index) {
        return true;
    }
    if done.contains(&index) {
        return false;
    }
    visiting.insert(index);
    for &n in &flow.nodes[index].successors {
        if cycle(flow, n, visiting, done) {
            return true;
        }
    }
    visiting.remove(&index);
    done.insert(index);
    false
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let part = view(source, name);
    let context = blank(&joined(header, source));
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif|include)\b").search(&context, 0).is_some() {
        return Ok(vec![]);
    }
    let Some(part) = part else { return Ok(vec![]) };
    let Some(arch) = arch else { return Ok(vec![]) };
    if !ARCHES.iter().any(|a| cs(a) == arch) || re(r"\b(?:volatile|_Atomic|asm|__asm__|setjmp|longjmp|for|while|do)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let body = part.body();
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&context).iter().map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let words: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    if macros.iter().any(|m| words.contains(m) || *m == cs("unsigned") || *m == cs("char")) {
        return Ok(vec![]);
    }
    let declarations = locals_for(&part);
    for d in &declarations {
        let n = re(&format!(r"\b(?!(?:return|goto|case)\b){IDENT}(?:\s+\**\s*|\s*\*+\s*){}\s*(?=[;=,\[])", esc(d.name(&part)))).find_all(body).len();
        if n != 1 {
            return Ok(vec![]);
        }
    }
    let Some(flow) = Flow::build(part.clone(), &declarations)? else { return Ok(vec![]) };
    if flow.nodes.len() > MAX_NODES {
        return Ok(vec![]);
    }
    let active = reachable(&flow, flow.entry, None);
    if let Some(e) = flow.entry {
        if cycle(&flow, e, &mut BTreeSet::new(), &mut BTreeSet::new()) {
            return Ok(vec![]);
        }
    }
    let clean = &part.clean;
    let reads = Reads::new(&part, context.clone(), arch.to_vec(), &flow.locals);
    let mut ordered: Vec<usize> = active.iter().copied().collect();
    ordered.sort_by_key(|&i| flow.nodes[i].start);
    let statement_p = cs(r"\s*(.+?)\s*=(?!=)\s*(.+);\s*");
    for store_index in ordered {
        let store = &flow.nodes[store_index];
        let text = &clean[store.start..store.end];
        let Some(statement) = fullmatch(&[&statement_p], DOTALL, text) else { continue };
        let Some(dest) = reads.load(super::pattern_repairs::group(text, &statement, 1)) else { continue };
        if dest.0 .0 != 8 {
            continue;
        }
        let mut rhs = unwrap(super::pattern_repairs::group(text, &statement, 2));
        if let Some((ty, inner)) = cast(&rhs) {
            if !byte(reads.scalar(&ty)) {
                continue;
            }
            rhs = inner;
        }
        let Some(addition) = binary(&unwrap(&rhs), &["+"]) else { continue };
        if unwrap(&addition.2) != cs("1") {
            continue;
        }
        let value = unwrap(&addition.0);
        if let Some(direct) = reads.load(&value) {
            if direct.1 != dest.1 || direct.0 .0 != 8 {
                continue;
            }
        } else {
            let Some(vt) = reads.lookup(&value) else { continue };
            if !byte(reads.scalar(vt)) {
                continue;
            }
            let definitions: Vec<usize> = active
                .iter()
                .copied()
                .filter(|&i| flow.nodes[i].defines.contains(&value) && !declarations.iter().any(|d| d.name(&part) == &value[..] && flow.nodes[i].start <= d.start && d.start < flow.nodes[i].end))
                .collect();
            if definitions.len() != 1 {
                continue;
            }
            let load_index = definitions[0];
            let load = &flow.nodes[load_index];
            let ltext = &clean[load.start..load.end];
            let assignment = fullmatch(&[&cs(&format!(r"{}\s*=\s*(.+);", esc(&value)))], DOTALL, ltext);
            let loaded = assignment.and_then(|a| reads.load(super::pattern_repairs::group(ltext, &a, 1)));
            let Some(loaded) = loaded else { continue };
            if loaded.1 != dest.1 || Some(loaded.0) != reads.scalar(vt) || reachable(&flow, flow.entry, Some(load_index)).contains(&store_index) {
                continue;
            }
            let after = reachable(&flow, Some(load_index), None);
            let corridor: Vec<usize> = after.iter().copied().filter(|&i| reachable(&flow, Some(i), None).contains(&store_index) && i != load_index && i != store_index).collect();
            let mut safe = true;
            for index in corridor {
                let n = &flow.nodes[index];
                let mut t = pystrip(&clean[n.start..n.end]).to_vec();
                if fullmatch(&[&cs(&format!(r"goto\s+{IDENT}\s*;|{IDENT}\s*:"))], 0, &t).is_some() {
                    continue;
                }
                if let Some(local) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*(.+);"))], DOTALL, &t) {
                    let target = super::pattern_repairs::group(&t, &local, 1).to_vec();
                    if target == value || reads.lookup(&target).is_none() {
                        safe = false;
                        break;
                    }
                    t = super::pattern_repairs::group(&t, &local, 2).to_vec();
                }
                if !reads.expression(&t, 0) {
                    safe = false;
                    break;
                }
            }
            if !safe {
                continue;
            }
        }
        let (root, offset) = dest.1;
        let unsigned = cat(&[&cs("((unsigned char *)"), &root, &cs(&format!(")[{offset}]"))]);
        let plain = cat(&[&cs("++"), &unsigned, &cs(";")]);
        let post = cat(&[&unsigned, &cs("++;")]);
        return Ok(vec![(FAMILY, edit(source, &[(store.start, store.end, plain)])), (FAMILY, edit(source, &[(store.start, store.end, post)]))]);
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "byte_increment_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), arch_of(a[3]).as_deref()) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}

