//! Rust-only repair: rewrite a global or field scalar compound update (`lv op= e;` or `lv = lv op e;`)
//! into a two-statement read-then-op-store through a shared typed local (`t = lv; lv = t op e;`).
//!
//! Unlike `compound_update_local` (which writes the three-statement form `upd1 = lv; upd1 op= e; lv = upd1;`
//! and declares a separate local per site), IDO `-O2` compiles the two-statement form `t = lv; lv = t - K;`
//! to `lui $v1; addiu $v1; lbu $v0, ($v1); addiu $tN, $v0, -K; sb $tN, ($v1)`, whereas both `lv -= K;` and
//! the three-statement form shift temp register allocation (e.g., `$v0/$t7` vs `$v1/$v0`). Sharing one local
//! per scalar type across all sites also avoids bloating IDO's stack frame when the same global is updated
//! in multiple switch arms.
//!
//! Motivated by a 310-instruction N64 IDO 7.1 `-O2` function where splitting three `u8` global compound
//! updates (`G -= 0xF;`) through one shared `u8` local (`t = G; G = t - 0xF;`) took the score from 205 to 0
//! (while the three-statement form scored 175).
use super::arm_block_support::{brace_pairs, statements};
use super::compiler_shape_repairs::fields;
use super::csource::{blank, strip};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::{cs, escape, rx, RustRepairMeta};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compound_update_two_step_local",
    families: &["compound_update_two_step_local"],
    needs: &["source", "name", "header", "arch"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compound_update_two_step_local";
const LIMIT: usize = 24;
const IDENT: &str = r"[A-Za-z_]\w*";
const OPS: &str = r"(?:<<|>>|[-+|&^*])";
const TYPE: &str = r"(?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*";
const STATEMENT_WORDS: [&str; 12] = [
    "return", "goto", "break", "continue", "case", "default", "if", "else", "do", "while", "for", "switch",
];
const KNOWN: [&str; 19] = [
    "s8", "u8", "s16", "u16", "s32", "u32", "char", "short", "int", "long", "unsigned char", "unsigned short",
    "unsigned int", "unsigned long", "signed char", "signed short", "signed int", "unsigned", "signed",
];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn full(pattern: &str, flags: u32, t: &[char]) -> Option<(Regex, Vec<Option<usize>>)> {
    let wrapped = cs(&format!(r"(?:{pattern})\Z"));
    let r = rx(&[&wrapped], flags);
    let m = r.match_at(t, 0)?;
    Some((r, m))
}

fn named(r: &Regex, t: &[char], m: &[Option<usize>], n: &str) -> Text {
    let k = r.names[n];
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

fn side_effect_free(text: &[char]) -> bool {
    if re(r"\+\+|--|,|[;{}?]|(?<![=!<>])=(?!=)").search(text, 0).is_some() {
        return false;
    }
    let sizeof = cs("sizeof");
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().all(|h| group(text, h, 1) == &sizeof[..])
}

fn top_level(text: &[char]) -> Text {
    let (mut out, mut depth) = (vec![], 0i64);
    for &c in text {
        let mut c = c;
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
            c = ' ';
        }
        out.push(if depth == 0 { c } else { ' ' });
    }
    out
}

fn needs_parens(rhs: &[char]) -> bool {
    let top = top_level(rhs);
    re(r"[-+*/%&|^<>]|<<|>>").search(&top, 0).is_some()
}

fn integer(spelling: &[char], context: &[char], arch: Option<&[char]>) -> Option<Text> {
    let sp = squash(spelling);
    if scalar(&sp, context, arch, &[]).is_some() || KNOWN.iter().any(|k| cs(k) == sp) {
        Some(sp)
    } else {
        None
    }
}

fn signature(part: &View) -> Text {
    let head = &part.clean[..part.opening];
    let from = head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    head[from..].to_vec()
}

fn is_local(part: &View, ident: &[char]) -> bool {
    let mut text = signature(part);
    text.push(';');
    text.extend_from_slice(part.body());
    re(&format!(r"[\w*]\s*\b{}\s*(?=[;=,)\[])", esc(ident))).search(&text, 0).is_some()
}

fn extern_(context: &[char], ident: &[char]) -> Option<(Text, bool)> {
    let pat = re_m(&format!(
        r"^\s*(?:extern\s+|static\s+)?({TYPE})\s+{}\s*(\[[^\]]*\])?\s*(?:=[^;]*)?;",
        esc(ident)
    ));
    let mut found: Vec<(Text, bool)> = vec![];
    for hit in pat.find_all(context) {
        let item = (squash(group(context, &hit, 1)), hit[4].is_some());
        if !found.contains(&item) {
            found.push(item);
        }
    }
    if found.len() == 1 { found.pop() } else { None }
}

fn type_of(part: &View, lvalue: &[char], header: &[char], arch: Option<&[char]>) -> Option<Text> {
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..part.opening]);
    let text = squash(lvalue);

    // Dereference cast: *(T *)(expr)
    if text.first() == Some(&'*') {
        if let Some((r, m)) = full(&format!(r"\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(.+\)"), DOTALL, &text) {
            return integer(group(&text, &m, 1), &context, arch);
        }
        return None;
    }

    // M2C_FIELD(base, T *, off)
    if let Some((_, m)) = full(&format!(r"M2C_FIELD\s*\([^;]+,\s*({TYPE})\s*\*\s*,\s*[^;,]+\)"), DOTALL, &text) {
        return integer(group(&text, &m, 1), &context, arch);
    }

    // Plain global identifier
    if full(IDENT, 0, &text).is_some() {
        if is_local(part, &text) {
            return None;
        }
        let (typ, is_array) = extern_(&context, &text)?;
        if is_array {
            return None;
        }
        return integer(&typ, &context, arch);
    }

    // Indexed global array: G[idx]
    if let Some((_, m)) = full(&format!(r"({IDENT})\s*\[[^\]]+\]"), DOTALL, &text) {
        let ident = group(&text, &m, 1);
        if is_local(part, ident) {
            return None;
        }
        let (typ, is_array) = extern_(&context, ident)?;
        if !is_array {
            return None;
        }
        return integer(&typ, &context, arch);
    }

    // Struct member access: base.field or base->field
    if let Some((_, m)) = full(&format!(r".+(?:\.|->)\s*({IDENT})"), DOTALL, &text) {
        let field = group(&text, &m, 1);
        let Some(entries) = fields(&context) else { return None };
        let mut found: Vec<Text> = vec![];
        for (_, fname, ftype, _) in entries {
            if fname == field {
                if let Some(int_t) = integer(&ftype, &context, arch) {
                    if !found.contains(&int_t) {
                        found.push(int_t);
                    }
                }
            }
        }
        if found.len() == 1 {
            return found.pop();
        }
    }

    None
}

#[derive(Clone)]
struct Site {
    start: usize,
    end: usize,
    lv: Text,
    op: Text,
    e: Text,
    typ: Text,
}

fn find_sites(part: &View, header: &[char], arch: Option<&[char]>) -> Vec<Site> {
    let clean = &part.clean;
    let Some(Some(mut pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else {
        return vec![];
    };
    if pairs.is_empty() {
        return vec![];
    }
    pairs.sort();
    let word = re(IDENT);
    let mut found = vec![];
    for (open, closing) in pairs {
        let Some(stmts) = statements(clean, open as isize + 1, closing as isize) else { continue };
        let label_rx = re(&format!(r"^(?:case\s+[^:]+:|default\s*:|{IDENT}\s*:)\s*"));
        for (mut start, end) in stmts {
            // Skip leading whitespace and any `case ...:` / `default:` / `label:` prefixes.
            while start < end && py_isspace(clean[start]) {
                start += 1;
            }
            while let Some(m) = label_rx.match_at(&clean[start..end], 0) {
                start += m[1].unwrap();
            }
            let text = strip(slice(clean, start, end)).to_vec();
            if text.is_empty() {
                continue;
            }
            if let Some(w) = word.match_at(&text, 0) {
                if STATEMENT_WORDS.iter().any(|k| cs(k) == text[..w[1].unwrap()]) {
                    continue;
                }
            }
            let (lv, op, e);
            if let Some((r, m)) = full(&format!(r"(?P<lv>[^;{{}}=]+?)\s*(?P<op>{OPS})=\s*(?P<e>[^;{{}}]+?)\s*;"), DOTALL, &text) {
                lv = named(&r, &text, &m, "lv");
                op = named(&r, &text, &m, "op");
                e = named(&r, &text, &m, "e");
            } else if let Some((r, m)) =
                full(r"(?P<lv>[^;{}=]+?)\s*=(?!=)\s*(?P<lv2>[^;{}=]+?)\s*(?P<op>[-+])\s*(?P<e>[^;{}]+?)\s*;", DOTALL, &text)
            {
                if squash(&named(&r, &text, &m, "lv")) != squash(&named(&r, &text, &m, "lv2")) {
                    continue;
                }
                e = named(&r, &text, &m, "e");
                if re(r"[-+|&^<>]").search(&top_level(&e), 0).is_some() {
                    continue;
                }
                lv = named(&r, &text, &m, "lv");
                op = named(&r, &text, &m, "op");
            } else {
                continue;
            }
            let (lv, e) = (strip(&lv).to_vec(), strip(&e).to_vec());
            if !(side_effect_free(&lv) && side_effect_free(&e)) {
                continue;
            }
            if let Some(typ) = type_of(part, &lv, header, arch) {
                found.push(Site { start, end, lv, op, e, typ });
            }
        }
    }
    found
}

fn declaration_places(part: &View, source: &[char]) -> Option<(Vec<usize>, Text)> {
    let clean = &part.clean;
    let declaration = format!(
        r"(?:(?:static|register|unsigned|signed|const|struct|union)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*\[[^;\]]*\])?\s*(?:=[^;]*)?;"
    );
    let word = re(IDENT);
    let mut last = None;
    for (start, end) in statements(clean, part.opening as isize + 1, part.end as isize - 1)? {
        let text = strip(slice(clean, start, end)).to_vec();
        let Some(w) = word.match_at(&text, 0) else { break };
        if STATEMENT_WORDS.iter().any(|k| cs(k) == text[..w[1].unwrap()]) || full(&declaration, 0, &text).is_none() {
            break;
        }
        last = Some(end);
    }
    let first_line = (part.opening..clean.len()).find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
    let tail = &source[first_line.min(source.len())..];
    let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent = if n == 0 { cs("    ") } else { tail[..n].to_vec() };
    let mut places = vec![];
    if let Some(l) = last {
        let line_end = (l..clean.len()).find(|&i| clean[i] == '\n');
        places.push(line_end.map_or(l, |i| i + 1));
    }
    if !places.contains(&first_line) {
        places.push(first_line);
    }
    Some((places, indent))
}

fn fresh_local_names(part: &View, header: &[char], count: usize) -> Vec<Text> {
    let mut out = vec![];
    let mut idx = 1usize;
    while out.len() < count {
        let cand = cs(&format!("upd{idx}"));
        idx += 1;
        let p = re(&format!(r"\b{}\b", esc(&cand)));
        if p.search(&part.clean, 0).is_none() && p.search(header, 0).is_none() {
            out.push(cand);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if strip(part.body()).is_empty() {
        return vec![];
    }
    let found = find_sites(&part, header, arch);
    if found.is_empty() {
        return vec![];
    }
    let Some((places, indent)) = declaration_places(&part, source) else { return vec![] };

    // Collect distinct scalar types in order of appearance so all sites of the same type share one local.
    let mut types_order: Vec<Text> = vec![];
    for s in &found {
        if !types_order.contains(&s.typ) {
            types_order.push(s.typ.clone());
        }
    }
    let fresh = fresh_local_names(&part, header, types_order.len());
    let mut local_for_type: BTreeMap<Text, Text> = BTreeMap::new();
    for (t, loc) in types_order.iter().zip(fresh.iter()) {
        local_for_type.insert(t.clone(), loc.clone());
    }

    let step_edit = |site: &Site, local: &[char]| -> Edit {
        let line = source[..site.start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let lead = &source[line..site.start];
        let own: Text = if strip(lead).is_empty() {
            let n = lead.iter().take_while(|&&c| c == ' ' || c == '\t').count();
            lead[..n].to_vec()
        } else {
            indent.clone()
        };
        let o: String = own.iter().collect();
        let l: String = local.iter().collect();
        let lv: String = site.lv.iter().collect();
        let op: String = site.op.iter().collect();
        let e_str: String = site.e.iter().collect();
        let rhs = if needs_parens(&site.e) { format!("({e_str})") } else { e_str };
        (site.start, site.end, cs(&format!("{l} = {lv};\n{o}{lv} = {l} {op} {rhs};")))
    };

    let decl_edit = |typ: &[char], local: &[char], place: usize| -> Edit {
        let mut line = indent.clone();
        line.extend_from_slice(typ);
        line.push(' ');
        line.extend_from_slice(local);
        line.extend(cs(";\n"));
        (place, place, line)
    };

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let mut push = |edits: Vec<Edit>| {
        if out.len() >= LIMIT {
            return;
        }
        let result = edit(source, &edits);
        if result != source && !seen.contains(&result) {
            seen.push(result.clone());
            out.push((cs(FAMILY), result));
        }
    };

    // 1. All sites simultaneously, sharing one local per scalar type (first priority for multi-arm functions).
    if found.len() > 1 {
        for &place in &places {
            let mut edits: Vec<Edit> = found.iter().map(|s| step_edit(s, &local_for_type[&s.typ])).collect();
            for t in &types_order {
                edits.push(decl_edit(t, &local_for_type[t], place));
            }
            push(edits);
        }

        // 2. All sites for each distinct lvalue (if more than one lvalue qualifies).
        let mut lvs: Vec<Text> = vec![];
        for s in &found {
            let sq = squash(&s.lv);
            if !lvs.contains(&sq) {
                lvs.push(sq);
            }
        }
        if lvs.len() > 1 {
            for lv_key in &lvs {
                let group_sites: Vec<&Site> = found.iter().filter(|s| squash(&s.lv) == *lv_key).collect();
                if group_sites.len() > 1 {
                    let typ = &group_sites[0].typ;
                    let loc = &local_for_type[typ];
                    let mut edits: Vec<Edit> = group_sites.iter().map(|s| step_edit(s, loc)).collect();
                    edits.push(decl_edit(typ, loc, places[0]));
                    push(edits);
                }
            }
        }
    }

    // 3. Individual-site variants.
    for site in &found {
        let loc = &local_for_type[&site.typ];
        for &place in &places {
            push(vec![step_edit(site, loc), decl_edit(&site.typ, loc, place)]);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_update_two_step_local.variants" => {
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref());
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, fname: &str, hdr: &str) -> Vec<String> {
        variants(&cs(src), &cs(fname), &cs(hdr), Some(&cs("mips")))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn rewrites_multi_site_global_u8_sharing_one_local() {
        let src = "\
extern u8 g_state;
void f(s32 mode) {
    s32 x;
    switch (mode) {
    case 0:
        g_state -= 0xF;
        return;
    case 1:
        g_state -= 0xF;
        return;
    case 2:
        g_state -= 0xF;
        return;
    }
}
";
        let out = run(src, "f", "");
        assert!(!out.is_empty());
        // First variant rewrites all 3 sites and declares ONE shared `u8 upd1;` at end of declarations.
        let first = &out[0];
        assert_eq!(first.matches("u8 upd1;").count(), 1, "{first}");
        assert_eq!(first.matches("upd1 = g_state;").count(), 3, "{first}");
        assert_eq!(first.matches("g_state = upd1 - 0xF;").count(), 3, "{first}");
        assert!(!first.contains("g_state -= 0xF;"), "{first}");
    }

    #[test]
    fn parenthesizes_compound_rhs_and_avoids_name_collision() {
        let src = "\
extern u16 g_val;
void f(s32 a, s32 b) {
    u16 upd1;
    upd1 = 1;
    g_val -= a + b;
}
";
        let out = run(src, "f", "");
        assert!(!out.is_empty());
        assert!(out[0].contains("u16 upd2;"), "{}", out[0]);
        assert!(out[0].contains("upd2 = g_val;"), "{}", out[0]);
        assert!(out[0].contains("g_val = upd2 - (a + b);"), "{}", out[0]);
    }

    #[test]
    fn skips_local_variables_and_side_effects() {
        let src = "\
extern u8 g_state;
void f(s32 x) {
    u8 loc = 0;
    loc -= 3;
    g_state -= next_step();
}
";
        let out = run(src, "f", "");
        assert!(out.is_empty(), "{out:?}");
    }
}
