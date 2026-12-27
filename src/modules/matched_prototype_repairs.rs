//! matched_prototype_repairs.py: candidate-owned integer prototypes tested against referenced selected matched C.
//! `variants(source, name, header, callees)` answers every case itself; nothing is left to Python.
use super::csource::{blank, find};
use super::integer_repair_support::{calls, edit, split_args, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "matched_integer_prototype";
const LIMIT: usize = 3;
/// Parameters of a callee: a sprite drawer with 14 is as sure as one with two, since the counts must agree.
const PARAMETERS: usize = 32;
pub const SPELLINGS: [(&str, &str); 19] = [
    ("signed char", "signed char"), ("unsigned char", "unsigned char"),
    ("short", "short"), ("short int", "short"), ("signed short", "short"), ("signed short int", "short"),
    ("unsigned short", "unsigned short"), ("unsigned short int", "unsigned short"),
    ("int", "int"), ("signed", "int"), ("signed int", "int"),
    ("unsigned", "unsigned int"), ("unsigned int", "unsigned int"),
    ("s8", "signed char"), ("u8", "unsigned char"), ("s16", "short"),
    ("u16", "unsigned short"), ("s32", "int"), ("u32", "unsigned int"),
];

fn spelling_of(s: &str) -> Option<&'static str> {
    SPELLINGS.iter().find(|e| e.0 == s).map(|e| e.1)
}

fn join_ws(t: &[char]) -> String {
    t.iter().collect::<String>().split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `TYPE`: the 19 spellings, longest first (a stable sort), spaces as `\s+`.
pub fn type_pattern() -> String {
    let mut names: Vec<&str> = SPELLINGS.iter().map(|e| e.0).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    names.iter().map(|n| escape(&n.chars().collect::<Vec<_>>()).iter().collect::<String>().replace("\\ ", r"\s+")).collect::<Vec<_>>().join("|")
}

pub struct Scalar {
    pub ty: (usize, usize),
    pub name: Option<Text>,
    pub spelling: &'static str,
}

/// `scalar(text, context, named)`.
pub fn scalar(ty_re: &str, text: &[char], context: &[char], named: bool) -> Option<Scalar> {
    let hit = fullmatch(&[&cs(&format!(r"\s*({ty_re})(?:\s+({IDENT}))?\s*"))], 0, text)?;
    let name = grp(text, &hit, 2).map(|n| n.to_vec());
    if named && name.is_none() { return None; }
    let spelling = join_ws(group(text, &hit, 1));
    if matches!(spelling.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32") {
        let canonical = spelling_of(&spelling).unwrap();
        let aliases = finditer(&re(&format!(r"\btypedef\s+([^;{{}}]+)\s+{spelling}\s*;")), context, 0, context.len());
        if aliases.is_empty() || aliases.iter().any(|a| spelling_of(&join_ws(group(context, a, 1))) != Some(canonical)) {
            return None;
        }
    }
    Some(Scalar { ty: span(&hit, 1), name, spelling: spelling_of(&spelling).unwrap() })
}

/// `text` with each include guard's `#ifndef X`, `#define X` and `#endif` lines blanked: m2c drafts open with such a
/// block (`M2C_DEFINES`) and project headers with another, and neither makes a declaration conditional.
fn unguarded(text: &[char]) -> Text {
    let mut out = text.to_vec();
    let directive = re_m(&format!(r"^[ \t]*#[ \t]*(ifndef|ifdef|if|elif|else|endif|define)\b(?:[ \t]+({IDENT}))?[^\n]*"));
    let lines = directive.find_all(text);
    let kind = |i: usize| group(text, &lines[i], 1).iter().collect::<String>();
    for open in 0..lines.len() {
        let guard = group(text, &lines[open], 2);
        if kind(open) != "ifndef" || open + 1 >= lines.len() || kind(open + 1) != "define" || group(text, &lines[open + 1], 2) != guard {
            continue;
        }
        let mut depth = 0;
        for i in open + 2..lines.len() {
            match kind(i).as_str() {
                "ifndef" | "ifdef" | "if" => depth += 1,
                "endif" if depth > 0 => depth -= 1,
                "endif" => {
                    for line in [open, open + 1, i] {
                        let (from, to) = span(&lines[line], 0);
                        out[from..to].fill(' ');
                    }
                    break;
                }
                // The guard's own `#else` or `#elif`: a real condition.
                "else" | "elif" if depth == 0 => break,
                _ => {}
            }
        }
    }
    out
}

/// A parameter list that takes nothing: `()` or `(void)`.
fn no_parameters(params: &[char]) -> bool {
    matches!(join_ws(params).as_str(), "" | "void")
}

fn count_char(t: &[char], c: char) -> usize { t.iter().filter(|&&x| x == c).count() }

/// `s32 f();` as the definition has it: its result and every parameter type, when all are integers and one is narrow. A
/// `void` definition only where no caller uses the result.
#[allow(clippy::too_many_arguments)]
fn whole_prototype(
    ty: &str, context: &[char], params: &(usize, usize), proto: &[Option<usize>], clean: &[char], body: &[char],
    callee: &[char], selected: &[char], definition: &[Option<usize>], actual: &[&[char]],
) -> Option<Vec<Edit>> {
    let types: Vec<&str> = actual.iter().map(|p| scalar(ty, p, context, true).map(|s| s.spelling)).collect::<Option<_>>()?;
    if !types.iter().any(|t| t.contains("char") || t.contains("short")) {
        return None;
    }
    let mut changes: Vec<Edit> = vec![(params.0, params.1, cs(&types.join(", ")))];
    let result = group(selected, definition, 1);
    let declared = group(clean, proto, 1);
    let (rs, re_) = span(proto, 1);
    if result == &cs("void")[..] {
        if declared != &cs("void")[..] {
            let word = callee.iter().collect::<String>();
            let uses = finditer(&re(&format!(r"\b{word}\b")), body, 0, body.len()).len();
            let statements = finditer(&re(&format!(r"(?:^|(?<=[;{{}}]))\s*{word}\s*\(")), body, 0, body.len()).len();
            if uses != statements {
                return None;
            }
            changes.push((rs, re_, cs("void")));
        }
    } else if declared == &cs("void")[..] {
        return None;
    } else {
        let spelled = scalar(ty, result, context, false)?.spelling;
        if scalar(ty, declared, context, false)?.spelling != spelled {
            changes.push((rs, re_, cs(spelled)));
        }
    }
    changes.sort_by_key(|c| c.0);
    Some(changes)
}

pub fn variants(source: &[char], name: &[char], header: &[char], callees: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if source.len().max(header.len()).max(callees.len()) > 64000 { return vec![] }
    let ty = type_pattern();
    let mut joined = source.to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let context = blank(&joined);
    let selected = blank(callees);
    let mut both = context.clone();
    both.push('\n');
    both.extend_from_slice(&selected);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(&unguarded(&both), 0).is_some() { return vec![] }
    let mut macros: Vec<Text> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&both) {
        let w = group(&both, &m, 1).to_vec();
        if !macros.contains(&w) { macros.push(w); }
    }
    let mut reserved: Vec<String> = vec!["void".into()];
    for (sp, _) in &SPELLINGS { for w in sp.split(' ') { reserved.push(w.to_string()); } }
    let name_s: String = name.iter().collect();
    for m in &macros {
        let ms: String = m.iter().collect();
        if ms == name_s || reserved.contains(&ms) { return vec![] }
    }
    let proto_re = re_m(&format!(
        r"(?:^|(?<=[;}}]))\s*(?:extern\s+)?({ty}|void)\s+({IDENT})\s*\(([^();{{}}]*)\)\s*;"
    ));
    let clean = &part.clean;
    let header_blank = blank(header);
    let body = part.body();
    let mut groups: Vec<Vec<Edit>> = vec![];
    // An `f();` whose matched definition takes narrow values: the callers may have extended each argument after all
    // (`sll 16; sra 16` before the `jal`), which only the whole prototype writes. Offered beside the result-only child.
    let mut narrowed: Vec<Vec<Edit>> = vec![];
    for proto in finditer(&proto_re, clean, 0, part.opening) {
        let callee = group(clean, &proto, 2);
        let (pstart, pend) = span(&proto, 0);
        if callee == name || macros.iter().any(|m| m == callee) || find(source, callee).is_some() { continue }
        let before = &clean[..pstart];
        if count_char(before, '{') != count_char(before, '}') { continue }
        let mut outside = before.to_vec();
        outside.extend_from_slice(slice(clean, pend, part.opening));
        outside.extend_from_slice(slice(clean, part.end, clean.len()));
        let word = re(&format!(r"\b{}\b", callee.iter().collect::<String>()));
        if word.search(&outside, 0).is_some() || word.search(&header_blank, 0).is_some() { continue }
        let sites = calls(&part, callee);
        let uses = finditer(&word, body, 0, body.len());
        if sites.is_empty() || sites.len() != uses.len()
            || re(&format!(r"\b(?:{ty})\s+{}\s*\(", callee.iter().collect::<String>())).search(body, 0).is_some() { continue }
        let Some((ss, se)) = find(&selected, callee) else { continue };
        let pattern = format!(
            r"(?:static\s+)?(?:inline\s+)?({ty}|void)\s+{}\s*\(([^()]*)\)\s*{{",
            callee.iter().collect::<String>()
        );
        let selected_text = super::csource::strip(slice(&selected, ss, se));
        let Some(definition) = fullmatch(&[&cs(&pattern), &cs(r"[\s\S]*}\s*")], 0, selected_text) else { continue };
        let defs = finditer(&re(&format!(r"\b{}\s*\([^;{{}}]*\)\s*{{", callee.iter().collect::<String>())), &selected, 0, selected.len());
        if defs.len() != 1 { continue }
        let proto_params_span = span(&proto, 3);
        let proto_params = group(clean, &proto, 3);
        let def_params = group(selected_text, &definition, 2);
        let declared: Vec<&[char]> = split_args(proto_params).iter().map(|&(a, b)| slice(proto_params, a, b)).collect();
        let actual: Vec<&[char]> = split_args(def_params).iter().map(|&(a, b)| slice(def_params, a, b)).collect();
        // A callee that takes nothing: only its result type can differ (`s32 f();` for a matched `u16 f(void)`).
        let nullary = no_parameters(proto_params) && no_parameters(def_params);
        // An unprototyped declaration (`u8 f();`): only its result type can be taken from the definition; giving it
        // the definition's parameters would add the narrowing conversions the callers never made.
        let unprototyped = !nullary && proto_params.iter().all(|&c| py_isspace(c)) && !actual.is_empty() && actual.len() <= PARAMETERS
            && !(actual.len() == 1 && actual[0].iter().copied().filter(|c| !py_isspace(*c)).eq("void".chars()));
        if !nullary && !unprototyped && !(1 <= actual.len() && actual.len() == declared.len() && declared.len() <= PARAMETERS) { continue }
        if sites.iter().any(|&(a, b)| split_args(slice(clean, a, b)).len() != if nullary { 0 } else { actual.len() }) { continue }
        if unprototyped {
            if let Some(change) = whole_prototype(&ty, &context, &proto_params_span, &proto, clean, body, callee, selected_text, &definition, &actual) {
                narrowed.push(change);
            }
        }
        let (declared, actual) = if unprototyped || nullary { (vec![], vec![]) } else { (declared, actual) };
        let mut old: Vec<Option<Scalar>> = declared.iter().map(|p| scalar(&ty, p, &context, false)).collect();
        let mut new: Vec<Option<Scalar>> = actual.iter().map(|p| scalar(&ty, p, &context, true)).collect();
        let ptr_pat = cs(&format!(r"\s*(void\s*\*)\s*({IDENT})?\s*"));
        for i in 0..declared.len() {
            if old[i].is_none() && new[i].is_none() {
                let (a, b) = (fullmatch(&[&ptr_pat], 0, declared[i]), fullmatch(&[&ptr_pat], 0, actual[i]));
                if let (Some(a), Some(b)) = (a, b) {
                    if let Some(bname) = grp(actual[i], &b, 2) {
                        old[i] = Some(Scalar { ty: span(&a, 1), name: grp(declared[i], &a, 2).map(|n| n.to_vec()), spelling: "void *" });
                        new[i] = Some(Scalar { ty: span(&b, 1), name: Some(bname.to_vec()), spelling: "void *" });
                    }
                }
            }
        }
        if old.iter().any(|o| o.is_none()) || new.iter().any(|o| o.is_none()) { continue }
        let (old, new): (Vec<Scalar>, Vec<Scalar>) = (old.into_iter().map(|o| o.unwrap()).collect(), new.into_iter().map(|o| o.unwrap()).collect());
        if old.iter().any(|p| p.name.as_deref() == Some(callee)) { continue }
        let proto_result = group(clean, &proto, 1);
        let def_result = group(selected_text, &definition, 1);
        let mut changes: Vec<Edit> = vec![];
        let (pv, dv) = (proto_result == &cs("void")[..], def_result == &cs("void")[..]);
        if pv || dv {
            if pv != dv { continue }
        } else {
            let (r0, r1) = (scalar(&ty, proto_result, &context, false), scalar(&ty, def_result, &context, false));
            let (Some(r0), Some(r1)) = (r0, r1) else { continue };
            if r0.spelling != r1.spelling {
                let (rs, re_) = span(&proto, 1);
                changes.push((rs, re_, cs(r1.spelling)));
            }
        }
        for (((a, _), before), after) in split_args(proto_params).iter().zip(&old).zip(&new) {
            if before.spelling != after.spelling {
                let start = proto_params_span.0 + a;
                changes.push((start + before.ty.0, start + before.ty.1, cs(after.spelling)));
            }
        }
        if !changes.is_empty() { groups.push(changes); }
        if groups.len() == LIMIT { break }
    }
    let mut proposals: Vec<Text> = vec![];
    let mut push = |t: Text| if !proposals.contains(&t) { proposals.push(t) };
    for g in &groups { push(edit(source, g)); }
    if groups.len() > 1 {
        let all: Vec<Edit> = groups.iter().flatten().cloned().collect();
        push(edit(source, &all));
    }
    if !narrowed.is_empty() {
        let all: Vec<Edit> = narrowed.into_iter().take(LIMIT).flatten().collect();
        let text = edit(source, &all);
        if !proposals.contains(&text) {
            proposals.push(text);
        }
    }
    proposals.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matched_prototype_repairs.variants" => {
            let (header, callees) = (a.get(2).map_or(vec![], |x| text(x)), a.get(3).map_or(vec![], |x| text(x)));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &callees), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned char u8;\ntypedef short s16;\ntypedef int s32;\n";

    #[test]
    fn unprototyped_declaration_takes_the_definitions_result_type_only() {
        let source = cs("u8 probe();\nvoid grid(s32 x) {\n    u8 seen;\n    seen = probe(x, 0, x);\n    if (seen) {\n        grid(x);\n    }\n}\n");
        let callee = cs("s32 probe(s16 x, s16 y, s16 z) {\n    return x < y;\n}\n");
        let out = variants(&source, &cs("grid"), &cs(HEADER), &callee);
        let texts: Vec<String> = out.into_iter().map(|(_, t)| t.into_iter().collect()).collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts[0].starts_with("int probe();\n"), "{}", texts[0]);
        assert!(texts[1].starts_with("int probe(short, short, short);\n"), "{}", texts[1]);
    }

    #[test]
    fn an_unprototyped_call_statement_takes_a_narrow_void_definition_whole() {
        let source = cs("s32 apply();\nvoid grid(s32 x) {\n    apply(x, x);\n}\n");
        let callee = cs("void apply(s16 value, s32 index) {\n    g = value + index;\n}\n");
        let out = variants(&source, &cs("grid"), &cs(HEADER), &callee);
        let text: String = out[0].1.iter().collect();
        assert!(text.starts_with("void apply(short, int);\n"), "{text}");
    }

    #[test]
    fn unprototyped_declaration_with_the_same_result_offers_only_the_whole_prototype() {
        let source = cs("s32 probe();\nvoid grid(s32 x) {\n    probe(x, 0, x);\n}\n");
        let callee = cs("s32 probe(s16 x, s16 y, s16 z) {\n    return x < y;\n}\n");
        let out = variants(&source, &cs("grid"), &cs(HEADER), &callee);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.starts_with("s32 probe(short, short, short);\n"), "{text}");
    }

    #[test]
    fn a_callee_that_takes_nothing_takes_the_definitions_result_type() {
        // An m2c draft: its guard block doesn't make the prototype conditional.
        let guard = "#ifndef M2C_DEFINES\n#define M2C_DEFINES\ntypedef s32 M2C_UNK;\n#endif\n\n";
        let header = cs("#ifndef GUARD_TYPES_H\n#define GUARD_TYPES_H\ntypedef unsigned short u16;\ntypedef int s32;\n#endif\n");
        for (declared, defined) in [("()", "(void)"), ("(void)", "(void)"), ("()", "()")] {
            let source = cs(&format!("{guard}s32 count{declared};\nvoid grid(void) {{\n    D += count() + 1;\n}}\n"));
            let callee = cs(&format!("u16 count{defined} {{\n    return D;\n}}\n"));
            let out = variants(&source, &cs("grid"), &header, &callee);
            assert_eq!(out.len(), 1, "{declared} {defined}");
            let text: String = out[0].1.iter().collect();
            assert!(text.contains(&format!("unsigned short count{declared};\n")), "{text}");
        }
        // Arguments the definition doesn't take, or a real condition: nothing.
        let callee = cs("u16 count(void) {\n    return D;\n}\n");
        for source in ["s32 count();\nvoid grid(void) {\n    D = count(1);\n}\n", "#ifdef OLD\n#endif\ns32 count();\nvoid grid(void) {\n    D = count();\n}\n"] {
            assert!(variants(&cs(source), &cs("grid"), &header, &callee).is_empty(), "{source}");
        }
    }

    #[test]
    fn a_callee_with_many_parameters_takes_its_matched_types() {
        let source = cs("void draw(s32, s32, int, s16, s32, s32, s32, s32, s32, s32);\nvoid grid(s32 x) {\n    draw(x, x, x, x, x, 0, 0, 2, 0xFF, x);\n}\n");
        let callee = cs("void draw(s16 x, s16 y, s16 w, s16 h, s32 image, s32 kind, u8 r, u8 g, u8 b, u8 a) {\n    put(x, y, w, h);\n}\n");
        let out = variants(&source, &cs("grid"), &cs(HEADER), &callee);
        assert_eq!(out.len(), 1);
        let text: String = out[0].1.iter().collect();
        assert!(text.starts_with("void draw(short, short, short, s16, s32, s32, unsigned char, unsigned char, unsigned char, unsigned char);\n"), "{text}");
    }
}
