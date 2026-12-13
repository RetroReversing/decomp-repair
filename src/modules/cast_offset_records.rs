//! cast_offset_records.py: casted byte offsets off a global, written as the typed table or record array the game
//! declared there. `variants(source, name, header)` answers `Err(())` (`ni`) where the Python raises or computes beyond
//! 128 bits (an expression with a `<<` by more than 100, an overflowing coefficient, a function without `{`, or
//! `compare_tree_default_switch` handing back).
use super::compare_tree_default_switch;
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from, splice, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "cast_offset_records";
const IDENT: &str = r"[A-Za-z_]\w*";
const SIZE_NAMES: [&str; 11] = ["s8", "u8", "char", "s16", "u16", "short", "s32", "u32", "int", "f32", "float"];
const TAG: &str = "CastRow";
const DECL_PAT: &str = r"^[ \t]*extern[ \t]+(?:signed[ \t]+|unsigned[ \t]+)?(?:char|s8|u8)[ \t]+(IDENT)[ \t]*\[[ \t]*\][ \t]*;[ \t]*\n";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn size_of(kind: &str) -> i128 {
    match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        _ => 4,
    }
}

/// The two ways an expression can fail: Python's `ValueError` (the caller handles it) or something the port hands back.
#[derive(Debug)]
enum E {
    Value,
    Hard,
}
type Form = BTreeMap<String, i128>;
type L<T> = Result<T, E>;

fn scale(form: &Form, k: i128) -> L<Form> {
    let mut out = Form::new();
    for (n, v) in form {
        let p = v.checked_mul(k).ok_or(E::Hard)?;
        if p != 0 {
            out.insert(n.clone(), p);
        }
    }
    Ok(out)
}
fn constant(form: &Form) -> L<i128> {
    if form.keys().any(|k| !k.is_empty()) {
        return Err(E::Value);
    }
    Ok(form.get("").copied().unwrap_or(0))
}

struct Linear<'a> {
    tokens: Vec<String>,
    at: usize,
    defs: &'a BTreeMap<String, Vec<Text>>,
    seen: Vec<String>,
}

impl<'a> Linear<'a> {
    fn new(text: &[char], defs: &'a BTreeMap<String, Vec<Text>>, seen: Vec<String>) -> L<Linear<'a>> {
        let token = re(r"\s*(0[xX][0-9a-fA-F]+|\d+|[A-Za-z_]\w*|<<|[-+*()&])[uUlL]*");
        let text = strip(text);
        let (mut tokens, mut at) = (vec![], 0);
        while at < text.len() {
            let Some(f) = token.match_at(text, at) else { return Err(E::Value) };
            tokens.push(st(group(text, &f, 1)));
            at = f[1].unwrap();
        }
        Ok(Linear { tokens, at: 0, defs, seen })
    }
    fn peek(&self) -> &str {
        self.tokens.get(self.at).map_or("", |s| s.as_str())
    }
    fn take(&mut self) -> String {
        let t = self.peek().to_string();
        self.at += 1;
        t
    }
    fn value(&mut self) -> L<Form> {
        let form = self.shift()?;
        if self.at != self.tokens.len() {
            return Err(E::Value);
        }
        Ok(form)
    }
    fn shift(&mut self) -> L<Form> {
        let mut form = self.add()?;
        while self.peek() == "<<" {
            self.take();
            let by = constant(&self.add()?)?;
            if by < 0 {
                return Err(E::Value);
            }
            if by > 100 {
                return Err(E::Hard);
            }
            form = scale(&form, 1i128 << by)?;
        }
        Ok(form)
    }
    fn add(&mut self) -> L<Form> {
        let mut form = self.mul()?;
        while self.peek() == "+" || self.peek() == "-" {
            let sign: i128 = if self.take() == "+" { 1 } else { -1 };
            for (n, k) in self.mul()? {
                let cur = form.get(&n).copied().unwrap_or(0);
                form.insert(n, cur.checked_add(sign.checked_mul(k).ok_or(E::Hard)?).ok_or(E::Hard)?);
            }
        }
        Ok(form.into_iter().filter(|(_, k)| *k != 0).collect())
    }
    fn mul(&mut self) -> L<Form> {
        let mut form = self.atom()?;
        while self.peek() == "*" {
            self.take();
            let other = self.atom()?;
            if other.keys().all(|k| k.is_empty()) {
                form = scale(&form, other.get("").copied().unwrap_or(0))?;
            } else {
                form = scale(&other, constant(&form)?)?;
            }
        }
        Ok(form)
    }
    fn atom(&mut self) -> L<Form> {
        let token = self.take();
        if token == "(" {
            if SIZE_NAMES.contains(&self.peek()) && self.at + 1 < self.tokens.len() && self.tokens[self.at + 1] == ")" {
                self.at += 2;
                return self.atom();
            }
            let form = self.shift()?;
            if self.take() != ")" {
                return Err(E::Value);
            }
            return Ok(form);
        }
        if token.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            let n = match int0(&cs(&token)) {
                Err(()) => return Err(E::Value),
                Ok(None) => return Err(E::Hard),
                Ok(Some(v)) => i128::try_from(v).map_err(|_| E::Hard)?,
            };
            let mut f = Form::new();
            if n != 0 {
                f.insert(String::new(), n);
            }
            return Ok(f);
        }
        if fullmatch(&[&cs(IDENT)], 0, &cs(&token)).is_none() {
            return Err(E::Value);
        }
        let single = |t: &str| -> Form { Form::from([(t.to_string(), 1)]) };
        if let Some(texts) = self.defs.get(&token) {
            if !self.seen.contains(&token) {
                let mut forms: Vec<Form> = vec![];
                for text in texts {
                    let mut seen = self.seen.clone();
                    seen.push(token.clone());
                    let parsed = Linear::new(text, self.defs, seen).and_then(|mut l| l.value());
                    match parsed {
                        Ok(f) => forms.push(f),
                        Err(E::Value) => return Ok(single(&token)),
                        Err(E::Hard) => return Err(E::Hard),
                    }
                }
                let kept: Vec<&Form> = forms.iter().filter(|f| !f.is_empty()).collect();
                if !kept.is_empty() && kept.iter().all(|f| **f == *kept[0]) && !kept[0].contains_key(&token) {
                    return Ok(kept[0].clone());
                }
            }
        }
        Ok(single(&token))
    }
}

fn definitions(body: &[char]) -> BTreeMap<String, Vec<Text>> {
    let mut found: BTreeMap<String, Vec<Text>> = BTreeMap::new();
    let r = re(&format!(r"(?<![\w.>\]*])({IDENT})\s*=(?!=)\s*([^;{{}}=]+);"));
    for m in r.find_all(body) {
        found.entry(st(group(body, &m, 1))).or_default().push(group(body, &m, 2).to_vec());
    }
    let names: Vec<String> = found.keys().cloned().collect();
    for n in names {
        let p = format!(r"(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--|[-+*/|&^]=|<<=|>>=)|(?&)\s*{n}\b");
        if re(&p).search(body, 0).is_some() {
            found.remove(&n);
        }
    }
    found
}

type Use = ((usize, usize), String, i128, Form);

fn accesses(clean: &[char], source: &[char], start: usize, end: usize, symbols: &[Text], defs: &BTreeMap<String, Vec<Text>>) -> L<(Vec<(Text, Vec<Use>)>, BTreeSet<Text>)> {
    let mut out: Vec<(Text, Vec<Use>)> = vec![];
    let mut refused: BTreeSet<Text> = BTreeSet::new();
    let access = re(&format!(r"(?<![\w)\]])\*\s*(?P<wrap>\(\s*)?\(\s*(?P<type>{})\s*\*\s*\)\s*\(", SIZE_NAMES.join("|")));
    let (wi, ti) = (access.names["wrap"], access.names["type"]);
    let byte_cast = re(r"\(\s*(?:char|s8|u8)\s*\*\s*\)");
    for found in finditer(&access, clean, start, end) {
        let Some(inner_end) = close_paren(clean, found[1].unwrap() - 1) else { continue };
        let mut stop = inner_end;
        if found[2 * wi].is_some() {
            let Some(rest) = re(r"\s*\)").match_at(clean, inner_end) else { continue };
            stop = rest[1].unwrap();
        }
        let expression = slice(source, found[1].unwrap(), inner_end - 1);
        let used: Vec<&Text> = symbols.iter().filter(|s| re(&format!(r"\b{}\b", st(s))).search(expression, 0).is_some()).collect();
        if used.is_empty() {
            continue;
        }
        let symbol = used[0].clone();
        if used.len() != 1 || re(&format!(r"\b{}\b", st(&symbol))).find_all(expression).len() != 1 {
            refused.extend(used.into_iter().cloned());
            continue;
        }
        let plain: Text = if re(&format!(r"(?&)\s*{}", st(&symbol))).search(expression, 0).is_some() {
            sub(&byte_cast, expression, &[]).iter().map(|&c| if c == '&' { ' ' } else { c }).collect()
        } else {
            expression.to_vec()
        };
        let parsed = Linear::new(&plain, defs, vec![]).and_then(|mut l| l.value());
        let mut form = match parsed {
            Ok(f) => f,
            Err(E::Value) => {
                refused.insert(symbol);
                continue;
            }
            Err(E::Hard) => return Err(E::Hard),
        };
        if form.remove(&st(&symbol)).unwrap_or(0) != 1 {
            refused.insert(symbol);
            continue;
        }
        let offset = form.remove("").unwrap_or(0);
        let ty = st(slice(clean, found[2 * ti].unwrap(), found[2 * ti + 1].unwrap()));
        let entry: Use = ((found[0].unwrap(), stop), ty, offset, form);
        match out.iter_mut().find(|e| e.0 == symbol) {
            Some(e) => e.1.push(entry),
            None => out.push((symbol, vec![entry])),
        }
    }
    Ok((out, refused))
}

fn index_of(form: &Form, size: i128) -> Option<String> {
    if form.is_empty() || form.values().any(|k| k % size != 0) {
        return None;
    }
    let terms: Vec<String> = form.iter().map(|(n, &k)| if k == size { n.clone() } else { format!("{n} * {}", k / size) }).collect();
    Some(terms.join(" + "))
}

/// (declaration text, replacements by span).
type Way = (String, Vec<((usize, usize), String)>);

fn hex_rows(v: i128) -> String {
    if v < 0 { format!("-{:07X}", -v) } else { format!("{v:08X}") }
}

fn plan(symbol: &str, uses: &[Use], header: &[char], source: &[char]) -> Vec<Way> {
    let base = uses.iter().map(|u| u.2).min().unwrap();
    let mut members: Vec<(i128, String)> = vec![];
    for u in uses {
        let key = u.2 - base;
        match members.iter().find(|m| m.0 == key) {
            Some(m) => {
                if m.1 != u.1 {
                    return vec![];
                }
            }
            None => members.push((key, u.1.clone())),
        }
    }
    let mut scales: Vec<Vec<i128>> = uses.iter().map(|u| u.3.values().copied().collect::<Vec<_>>()).collect();
    for s in scales.iter_mut() {
        s.sort();
    }
    scales.sort();
    scales.dedup();
    if scales.len() != 1 || scales[0].len() != 1 {
        return vec![];
    }
    let stride = scales[0][0];
    if stride <= 0 {
        return vec![];
    }
    if members.len() == 1 {
        let kind = &members[0].1;
        let size = size_of(kind);
        if stride != size || base % size != 0 || base < 0 {
            return vec![];
        }
        let mut texts = vec![];
        for (span, _, _, form) in uses {
            let index = index_of(form, size).unwrap();
            texts.push((*span, if base == 0 { format!("{symbol}[{index}]") } else { format!("{symbol}[({index}) + {}]", base / size) }));
        }
        return vec![(format!("extern {kind} {symbol}[];\n"), texts)];
    }
    let mut ordered = members.clone();
    ordered.sort();
    let mut at = 0i128;
    let mut lines: Vec<String> = vec![];
    for (offset, kind) in &ordered {
        let size = size_of(kind);
        if *offset < at || offset % size != 0 || offset + size > stride {
            return vec![];
        }
        if *offset > at {
            lines.push(format!("    char pad{at:X}[{:#x}];", offset - at));
        }
        lines.push(format!("    {kind} m{offset:X};"));
        at = offset + size;
    }
    if stride > at {
        lines.push(format!("    char pad{at:X}[{:#x}];", stride - at));
    }
    let mut indices: Vec<String> = vec![];
    for u in uses {
        match index_of(&u.3, stride) {
            Some(i) => indices.push(i),
            None => return vec![],
        }
    }
    let tag = format!("{TAG}_{symbol}");
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if re(&format!(r"\b{tag}\b")).search(&both, 0).is_some() {
        return vec![];
    }
    let record = format!("typedef struct {{\n{}\n}} {tag};\n", lines.join("\n"));
    let mut out: Vec<Way> = vec![];
    let addr = fullmatch(&[&cs(r"D_([0-9A-F]{8})")], 0, &cs(symbol));
    if let (Some(a), true) = (&addr, base != 0) {
        let digits = &cs(symbol)[a[2].unwrap()..a[3].unwrap()];
        let rows = format!("D_{}", hex_rows(i128::from_str_radix(&st(digits), 16).unwrap() + base));
        if re(&format!(r"\b{rows}\b")).search(&both, 0).is_none() {
            let reps = uses.iter().zip(&indices).map(|(u, i)| (u.0, format!("{rows}[{i}].m{:X}", u.2 - base))).collect();
            out.push((format!("{record}extern {tag} {rows}[];\n"), reps));
        }
    }
    if base >= 0 {
        let pad = if base != 0 { format!("    char pad[{base:#x}];\n") } else { String::new() };
        let whole = format!("typedef struct {{\n{pad}    {tag} rows[1];\n}} {tag}Table;\n");
        let reps = uses.iter().zip(&indices).map(|(u, i)| (u.0, format!("{symbol}.rows[{i}].m{:X}", u.2 - base))).collect();
        out.push((format!("{record}{whole}extern {tag}Table {symbol};\n"), reps));
    }
    out
}

fn drop_unread(source: &[char], name: &[char], candidates: &BTreeSet<String>) -> R<Text> {
    let mut source = source.to_vec();
    let mut changed = true;
    let types = "s8|u8|s16|u16|s32|u32|int|short|char";
    while changed {
        changed = false;
        for local in candidates {
            let (a0, a1) = find(&source, name).ok_or(())?;
            let mut body = slice(&source, a0, a1).to_vec();
            let clean = blank(&body);
            let assignments = re(&format!(r"(?<![\w.>]){local}\s*=(?!=)[^;{{}}]*;")).find_all(&clean);
            if assignments.is_empty() {
                continue;
            }
            let mut rest = clean.clone();
            for m in assignments.iter().rev() {
                rest = [&rest[..m[0].unwrap()], &rest[m[1].unwrap()..]].concat();
            }
            rest = sub(&re(&format!(r"\b(?:{types})\s+{local}\s*;")), &rest, &[]);
            if re(&format!(r"\b{local}\b")).search(&rest, 0).is_some() {
                continue;
            }
            for m in assignments.iter().rev() {
                body = [&body[..m[0].unwrap()], &body[m[1].unwrap()..]].concat();
            }
            body = sub(&re(&format!(r"\n[ \t]*(?:{types})[ \t]+{local}[ \t]*;")), &body, &[]);
            body = sub(&re(r"\n[ \t]+(?=\n)"), &body, &[]);
            source = [&source[..a0], &body[..], &source[a1..]].concat();
            changed = true;
        }
    }
    Ok(source)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let head = blank(slice(source, 0, span.0));
    let hb = blank(header);
    let decl = re_m(&DECL_PAT.replace("IDENT", IDENT));
    let symbols: Vec<Text> = decl
        .find_all(&head)
        .iter()
        .map(|m| group(&head, m, 1).to_vec())
        .filter(|s| re(&format!(r"\b{}\b", st(s))).search(&hb, 0).is_none())
        .collect();
    if symbols.is_empty() {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let opening = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0).ok_or(())?;
    let defs = definitions(slice(&clean, opening, span.1));
    let (uses, refused) = accesses(&clean, source, opening, span.1, &symbols, &defs).map_err(|_| ())?;
    let region = slice(&clean, opening, span.1);
    let mut plans: Vec<(Text, Vec<Way>)> = vec![];
    for (symbol, found) in &uses {
        if refused.contains(symbol) || re(&format!(r"\b{}\b", st(symbol))).find_all(region).len() != found.len() {
            continue;
        }
        let ways = plan(&st(symbol), found, header, source);
        if !ways.is_empty() {
            plans.push((symbol.clone(), ways));
        }
    }
    if plans.is_empty() {
        return Ok(vec![]);
    }
    let ident = re(IDENT);
    let mut read: BTreeSet<String> = BTreeSet::new();
    for (symbol, _) in &plans {
        let found = &uses.iter().find(|u| &u.0 == symbol).unwrap().1;
        for u in found {
            let t = slice(&clean, (u.0).0, (u.0).1);
            for m in ident.find_all(t) {
                let n = st(group(t, &m, 0));
                if defs.contains_key(&n) {
                    read.insert(n);
                }
            }
        }
    }
    for _ in 0..3 {
        let snapshot: Vec<String> = read.iter().cloned().collect();
        for local in snapshot {
            for t in &defs[&local] {
                for m in ident.find_all(t) {
                    let n = st(group(t, &m, 0));
                    if defs.contains_key(&n) {
                        read.insert(n);
                    }
                }
            }
        }
    }
    let longest = plans.iter().map(|p| p.1.len()).max().unwrap();
    let mut out: Vec<(String, Text)> = vec![];
    for choice in 0..longest {
        let mut edits: Vec<((usize, usize), Text)> = vec![];
        let mut declarations: Vec<(Text, String)> = vec![];
        for (symbol, ways) in &plans {
            let way = &ways[choice.min(ways.len() - 1)];
            declarations.push((symbol.clone(), way.0.clone()));
            for (span, r) in &way.1 {
                edits.push((*span, cs(r)));
            }
        }
        edits.sort();
        let ordered: Vec<Edit> = edits.into_iter().rev().map(|((a, b), r)| (a, b, r)).collect();
        let mut text = splice(source.to_vec(), &ordered);
        for (symbol, declaration) in &declarations {
            let p = re_m(&format!(
                r"^[ \t]*extern[ \t]+(?:signed[ \t]+|unsigned[ \t]+)?(?:char|s8|u8)[ \t]+{}[ \t]*\[[ \t]*\][ \t]*;[ \t]*\n",
                st(symbol)
            ));
            if let Some(m) = p.search(&text, 0) {
                text = [&text[..m[0].unwrap()], &cs(declaration)[..], &text[m[1].unwrap()..]].concat();
            }
        }
        let text = drop_unread(&text, name, &read)?;
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    if let Some((family, text)) = out.first().cloned() {
        let children = compare_tree_default_switch::variants(&text, name).ok_or(())?;
        if let Some((_, child)) = children.into_iter().next() {
            out.push((family, child));
        }
    }
    let _ = slice_from;
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_offset_records.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
