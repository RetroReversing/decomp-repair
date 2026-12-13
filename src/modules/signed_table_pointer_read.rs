//! signed_table_pointer_read.py: retype a read through a stable table pointer to match the target's byte signedness.
//! Returns `None`/`"ni"` when Python raises (`AttributeError` on non-string flag or `asm`, `TypeError` on `header=None`,
//! or `brace_pairs` outer `None`).
use super::arm_block_support::brace_pairs;
use super::csource::{blank, rfind_str, splitlines, strip, sub};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "signed_table_pointer_read";
const LIMIT: usize = 6;

fn re_decl() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(&format!(r"^[ \t]*(?P<type>u8|s8)\s*\*\s*(?P<name>{IDENT})\s*;[ \t]*$")))
}

fn bad_flag(flag: &[char]) -> bool {
    ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"]
        .iter()
        .any(|p| {
            let pc = cs(p);
            flag.len() >= pc.len() && flag[..pc.len()] == pc[..]
        })
}

fn ty(op: &[char]) -> Text {
    let op_s: String = op.iter().collect();
    cs(match op_s.as_str() {
        "lb" => "s8",
        "lbu" => "u8",
        "lh" => "s16",
        "lhu" => "u16",
        _ => "s32",
    })
}

fn add_op(m: &mut BTreeMap<Text, Vec<Text>>, k: Text, op: Text) {
    let v = m.entry(k).or_default();
    if !v.contains(&op) {
        v.push(op);
    }
}

struct Held(Vec<(Text, Text)>);
impl Held {
    fn get(&self, r: &[char]) -> Option<Text> {
        self.0.iter().find(|(k, _)| k == r).map(|x| x.1.clone())
    }
    fn pop(&mut self, r: &[char]) {
        self.0.retain(|(k, _)| k != r);
    }
    fn set(&mut self, r: &[char], v: Text) {
        self.pop(r);
        self.0.push((r.to_vec(), v));
    }
}

fn address_widths(asm: &[char]) -> BTreeMap<Text, Text> {
    let comment_re = re(r"/\*.*?\*/");
    let load_re = re(r"(lbu|lb|lhu|lh|lw)\s+(\$\w+)\s*,\s*(.*)\((\$\w+)\)");
    let direct_re = re(r"%lo\(\s*([A-Za-z_]\w*)\s*\)\Z");
    let made_re = re(&format!(r"addiu\s+(\$\w+)\s*,\s*\$\w+\s*,\s*%lo\(\s*({IDENT})\s*\)"));
    let added_re = re(r"addu\s+(\$\w+)\s*,\s*(\$\w+)\s*,\s*(\$\w+)");
    let written_re = re(r"(?!s[bhw]\b|b|j)[a-z][\w.]*\s+(\$\w+)\s*,");

    let mut found: BTreeMap<Text, Vec<Text>> = BTreeMap::new();
    let mut held = Held(vec![]);
    for line in splitlines(asm) {
        let no_cmt = sub(&comment_re, line, &[]);
        let text = strip(&no_cmt);
        if let Some(load) = load_re.match_at(text, 0) {
            let off = strip(group(text, &load, 3));
            let sym = match direct_re.match_at(off, 0) {
                Some(d) => Some(group(off, &d, 1).to_vec()),
                None => held.get(group(text, &load, 4)),
            };
            if let Some(s) = sym {
                add_op(&mut found, s, group(text, &load, 1).to_vec());
            }
            held.pop(group(text, &load, 2));
            continue;
        }
        if let Some(m) = made_re.match_at(text, 0) {
            held.set(group(text, &m, 1), group(text, &m, 2).to_vec());
            continue;
        }
        if let Some(m) = added_re.match_at(text, 0) {
            let sym = held.get(group(text, &m, 2)).or_else(|| held.get(group(text, &m, 3)));
            let d = group(text, &m, 1);
            held.pop(d);
            if let Some(s) = sym {
                held.set(d, s);
            }
            continue;
        }
        if let Some(w) = written_re.match_at(text, 0) {
            held.pop(group(text, &w, 1));
        }
    }
    found
        .into_iter()
        .filter(|(_, ops)| ops.len() == 1)
        .map(|(k, ops)| (k, ty(&ops[0])))
        .collect()
}

fn aliases(body: &[char], sym: &[char]) -> Vec<Text> {
    let mut found = vec![];
    let decl = rx(&[&cs(&format!(r"^[ \t]*(?:char|s8|u8)\s*\*\s*(?P<p>{IDENT})\s*;"))], MULTILINE);
    for d in decl.find_all(body) {
        let p = group(body, &d, 1);
        let p_esc = escape(p);
        let w = rx(
            &[&cs(r"(?<![\w.>*])\b"), &p_esc, &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;]*);")],
            0,
        );
        let writes: Vec<&[char]> = w.find_all(body).iter().map(|c| group(body, c, 1)).collect();
        let bad = rx(
            &[
                &cs(r"(?:\+\+|--)\s*"),
                &p_esc,
                &cs(r"\b|\b"),
                &p_esc,
                &cs(r"\s*(?:\+\+|--)|[(,=]\s*&\s*"),
                &p_esc,
                &cs(r"\b"),
            ],
            0,
        );
        if !writes.is_empty() && writes.iter().all(|v| strip(v) == sym) && bad.search(body, 0).is_none() {
            found.push(p.to_vec());
        }
    }
    found
}

pub fn variants(
    source: &[char],
    name: &[char],
    asm: &[char],
    header: &[char],
    flags: &[Text],
) -> Option<Vec<(Text, Text)>> {
    variants_inner(source, name, Some(asm), Some(header), flags)
}

fn variants_inner(
    source: &[char],
    name: &[char],
    asm: Option<&[char]>,
    header: Option<&[char]>,
    flags: &[Text],
) -> Option<Vec<(Text, Text)>> {
    if flags.iter().any(|f| bad_flag(f)) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);

    let dir_matches = re_m(r"^\s*#.*(?:\\\n.*)*").find_all(&context);
    let mut directives = vec![];
    for (idx, m) in dir_matches.iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&directives, 0).is_some() {
        return Some(vec![]);
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&directives)
        .into_iter()
        .map(|m| group(&directives, &m, 1).to_vec())
        .collect();
    if macros.contains(&cs("s8")) || macros.contains(&cs("u8")) || macros.contains(name) {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    let Some(braces) = brace_pairs(clean, part.opening as isize, part.end as isize)? else {
        return Some(vec![]);
    };
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|volatile|_Atomic|typeof|__typeof__|__alignof__|_Generic)\b")
            .search(body, 0)
            .is_some()
    {
        return Some(vec![]);
    }
    let asm = asm.unwrap_or(&[]);
    let mut direct: BTreeMap<Text, BTreeSet<Text>> = BTreeMap::new();
    for m in re(&format!(r"\b(lbu|lb|lhu|lh|lw)\s+\$\w+\s*,\s*%lo\(\s*({IDENT})\s*\)")).find_all(asm) {
        direct
            .entry(group(asm, &m, 2).to_vec())
            .or_default()
            .insert(group(asm, &m, 1).to_vec());
    }
    let blank_context = blank(&context);
    let mips = cs("mips");
    let s8_cs = cs("s8");
    let u8_cs = cs("u8");
    let lb_cs = cs("lb");
    let lbu_cs = cs("lbu");
    let ident_re = re(IDENT);
    let used_macros: Vec<Text> = ident_re
        .find_all(body)
        .into_iter()
        .map(|m| group(body, &m, 0).to_vec())
        .filter(|id| macros.contains(id))
        .collect();

    let mut result = vec![];
    for (symbol, wanted) in address_widths(asm) {
        if wanted != s8_cs && wanted != u8_cs {
            continue;
        }
        let expected_op = if wanted == s8_cs { &lb_cs } else { &lbu_cs };
        let Some(ops) = direct.get(&symbol) else { continue };
        if ops.len() != 1 || ops.first() != Some(expected_op) || macros.contains(&symbol) {
            continue;
        }
        let sym_esc: String = escape(&symbol).iter().collect();
        if re(&format!(
            r"\bextern\s+(?:char|s8|u8|unsigned\s+char|signed\s+char)\s+{sym_esc}\s*\[\s*\]\s*;"
        ))
        .search(clean, 0)
        .is_none()
        {
            continue;
        }
        let sym_shadow = format!(
            r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+){sym_esc}\s*(?:[;=,\[)]|$)"
        );
        let sig_start = rfind_str(clean, name, part.opening);
        let sig_slice = if sig_start < 0 {
            &clean[clean.len().saturating_sub(1)..part.end]
        } else {
            &clean[sig_start as usize..part.end]
        };
        if re(&sym_shadow).search(sig_slice, 0).is_some() {
            continue;
        }
        let wanted_is_signed = wanted == s8_cs;
        for base in aliases(&clean[part.opening..part.end], &symbol) {
            let declarations: Vec<_> = finditer(re_decl(), clean, part.opening + 1, part.end)
                .into_iter()
                .filter(|d| group(clean, d, 2) == base.as_slice())
                .collect();
            if declarations.len() != 1 || macros.contains(&base) {
                continue;
            }
            let base_esc: String = escape(&base).iter().collect();
            if re(&format!(r"(?&)\s*\(*\s*{base_esc}\b")).search(body, 0).is_some() {
                continue;
            }
            let declared = group(clean, &declarations[0], 1);
            if declared == wanted.as_slice()
                || scalar(declared, &blank_context, Some(&mips), &[]) != Some((8, declared == s8_cs.as_slice()))
                || scalar(&wanted, &blank_context, Some(&mips), &[]) != Some((8, wanted_is_signed))
            {
                continue;
            }
            if re(&format!(r"\b(?:{base_esc}|{sym_esc})\b")).search(&directives, 0).is_some() {
                continue;
            }
            if used_macros.iter().any(|mac| {
                let m_esc: String = escape(mac).iter().collect();
                re(&format!(r"\b{m_esc}\s*\([^;{{}}]*\b{base_esc}\b")).search(body, 0).is_some()
            }) {
                continue;
            }
            let shadow = format!(
                r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)(?P<name>{base_esc})\s*(?:[;=,\[)]|$)"
            );
            let decl_name_start = declarations[0][4].unwrap();
            if re(&shadow)
                .find_all(body)
                .into_iter()
                .any(|m| part.opening + 1 + m[2].unwrap() != decl_name_start)
            {
                continue;
            }
            let assignments = re(&format!(r"(?<![\w.>]){base_esc}\s*=\s*{sym_esc}\s*;")).find_all(body);
            if assignments.len() != 1 {
                continue;
            }
            let assignment_start = part.opening + 1 + assignments[0][0].unwrap();
            let assignment_end = part.opening + 1 + assignments[0][1].unwrap();
            let prefix = rstrip(slice(clean, part.opening + 1, assignment_start));
            if let Some(&last) = prefix.last() {
                if !";{}".contains(last) {
                    continue;
                }
            }
            let read_re = re(&format!(r"\*\s*\(\s*{base_esc}\s*\+\s*{IDENT}\s*\)"));
            let wanted_s: String = wanted.iter().collect();
            for hit in finditer(&read_re, clean, part.opening + 1, part.end) {
                let h_start = hit[0].unwrap();
                let h_end = hit[1].unwrap();
                if h_start < assignment_end || braces.iter().any(|&(a, b)| a < assignment_start && assignment_start < b && b < h_start) {
                    continue;
                }
                if re(&format!(r"\b(?:goto|case|default)\b|(?<![\w?:]){IDENT}\s*:(?!:)"))
                    .search(&clean[assignment_end..h_start], 0)
                    .is_some()
                {
                    continue;
                }
                let before = rstrip(slice(clean, part.opening + 1, h_start));
                let after = &clean[h_end..];
                if before.ends_with(&[')'])
                    || before.ends_with(&[']'])
                    || re(r"(?:\+\+|--)\s*\(*\s*$").search(before, 0).is_some()
                    || re(r"(?&)\s*\(*\s*$").search(before, 0).is_some()
                    || re(r"\bsizeof\s*\(*\s*$").search(before, 0).is_some()
                    || (re(r"\w$").search(before, 0).is_some() && re(r"\breturn$").search(before, 0).is_none())
                    || re(r"\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))").match_at(after, 0).is_some()
                {
                    continue;
                }
                result.push((
                    cs(FAMILY),
                    edit(source, &[(h_start + 1, h_start + 1, cs(&format!("({wanted_s} *)")))]),
                ));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_table_pointer_read.variants" => {
            let ffi = is_ffi(a);
            let flags: Vec<Text> = if a.len() <= 4 || a[4] == "none" || (ffi && a[4] == "0") {
                vec![]
            } else if a[4].starts_with('[') {
                let mut out = vec![];
                for item in items(a[4]) {
                    if item == "none" || item.starts_with('[') || (ffi && !item.starts_with("u:")) {
                        return Some("ni".into());
                    }
                    let t = text(item);
                    if bad_flag(&t) {
                        return Some("[]".into());
                    }
                    out.push(t);
                }
                out
            } else if ffi && !a[4].starts_with("u:") {
                return Some("ni".into());
            } else {
                let chars = text(a[4]);
                for &c in &chars {
                    if bad_flag(&[c]) {
                        return Some("[]".into());
                    }
                }
                chars.into_iter().map(|c| vec![c]).collect()
            };
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let source = text(a[0]);
            let fname = text(a[1]);
            if view(&source, &fname).is_none() {
                return Some("[]".into());
            }
            let header = if a.len() <= 3 {
                Some(vec![])
            } else if a[3] == "none" || (ffi && !a[3].starts_with("u:")) {
                None
            } else {
                Some(text(a[3]))
            };
            let asm = if a.len() <= 2 || a[2] == "none" || (ffi && a[2] == "0") {
                Some(vec![])
            } else if ffi && !a[2].starts_with("u:") {
                None
            } else {
                Some(text(a[2]))
            };
            if header.is_none() || asm.is_none() {
                return Some("ni".into());
            }
            Some(
                variants_inner(&source, &fname, asm.as_deref(), header.as_deref(), &flags)
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
