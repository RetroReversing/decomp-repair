//! measured_kmc_carriers.py: KMC repairs for measured scalar, stack and loop lifetimes.
//! The patterns are the Python module's own, copied expanded (generated from the compiled patterns).
//! `None` (`ni`): Python would raise (a hexadecimal digit that is not ASCII in `normalized_integer_lines`, a number beyond `i128`).
use super::ido_mapped_poll::{fullmatch, search, words, Named};
use super::integer_repair_support::{edit, integer, view, View, NUMBER, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, re, slice};
use super::{cs, escape};
use crate::scan::py_isalnum;

type Text = Vec<char>;

const NARROW: &str = r##"u16\ (?P<narrow>[A-Za-z_]\w*);\ void\ \*(?P<record>[A-Za-z_]\w*);\ (?P=record)\ =\ M2C_FIELD\((?P<context>[A-Za-z_]\w*),\ void\ \*\*,\ (?P<pointer>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);\ (?P=narrow)\ =\ M2C_FIELD\((?P<input>[A-Za-z_]\w*),\ u16\ \*,\ 0\);\ if\ \(M2C_FIELD\((?P=record),\ s32\ \*,\ (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ !=\ (?P=narrow)\)\ \{\ M2C_FIELD\((?P=record),\ s32\ \*,\ (?P=field)\)\ =\ \(s32\)\ (?P=narrow);\ if\ \(\(\*M2C_FIELD\((?P=context),\ s32\ \*\*,\ (?P<test>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ <\ (?P<bound>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ \&\&\ \(M2C_FIELD\((?P=input),\ s32\ \*,\ (?P<flag>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ ==\ (?P<enabled>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\)\ \{\ M2C_FIELD\(\&(?P<global>[A-Za-z_]\w*),\ s8\ \*,\ (?P<byte>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ =\ \(s8\)\ (?P=narrow);\ \}\ \}"##;
const COPY: &str = r##"int\ (?P<zero>[A-Za-z_]\w*);\ s32\ (?P<index>[A-Za-z_]\w*);\ u8\ \*(?P<src>[A-Za-z_]\w*);\ u8\ \*(?P<dst>[A-Za-z_]\w*);\ u8\ (?P<byte>[A-Za-z_]\w*);\ (?P=src)\ =\ (?P<input>[A-Za-z_]\w*);\ (?P=dst)\ =\ (?P<output>[A-Za-z_]\w*);\ (?P=index)\ =\ 0;\ (?P=zero)\ =\ 0;\ if\ \((?P<count>[A-Za-z_]\w*)\ >\ (?P=zero)\)\ \{\ do\ \{\ (?P=byte)\ =\ \*(?P=src);\ (?P=src)\ \+=\ 1;\ (?P=index)\ \+=\ 1;\ \*(?P=dst)\ =\ (?P=byte);\ (?P=dst)\ \+=\ 1;\ \}\ while\ \((?P=index)\ <\ (?P=count)\);\ \}"##;
const BOUND: &str = r##"int\ (?P<zero>[A-Za-z_]\w*);\ s32\ (?P<index>[A-Za-z_]\w*);\ s32\ (?P<result>[A-Za-z_]\w*);\ void\ \*(?P<cursor>[A-Za-z_]\w*);\ (?P=result)\ =\ 1;\ (?P=cursor)\ =\ M2C_FIELD\(\&(?P<table>[A-Za-z_]\w*),\ void\ \*\*,\ (?P<base>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);\ (?P=index)\ =\ 0;\ (?P=zero)\ =\ 0;\ if\ \(M2C_FIELD\(\&(?P<count>[A-Za-z_]\w*),\ s32\ \*,\ (?P<offset>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ >\ (?P=zero)\)\ \{\ do\ \{\ (?P=index)\ \+=\ 1;\ (?P=result)\ \&=\ \-\(M2C_FIELD\((?P=cursor),\ s32\ \*,\ (?P<key>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\ !=\ M2C_FIELD\((?P<input>[A-Za-z_]\w*),\ s32\ \*,\ (?P<compare>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\)\);\ (?P=cursor)\ \+=\ (?P<step>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*);\ \}\ while\ \(\((?P=index)\ <\ M2C_FIELD\(\&(?P=count),\ s32\ \*,\ (?P=offset)\)\)\ \&\ \((?P=result)\ !=\ 0\)\);\ \}\ return\ (?P=result);"##;
const RECORD: &str = r##"s32\ (?P<state>[A-Za-z_]\w*);\ (?P=state)\ =\ (?P<call>[A-Za-z_]\w*)\(1\);\ \(\((?P<desttype>[A-Za-z_]\w*)\*\)(?P<object>[A-Za-z_]\w*)\)\->(?P<destvalue>[A-Za-z_]\w*)\ =\ \(s32\)\ \(\((?P<srctype>[A-Za-z_]\w*)\*\)(?P<global>[A-Za-z_]\w*)\)\->(?P<srcvalue>[A-Za-z_]\w*);\ \(\((?P=desttype)\*\)(?P=object)\)\->(?P<head>[A-Za-z_]\w*)\ =\ \(void\ \*\)\ \(\((?P=srctype)\*\)(?P=global)\)\->(?P=head);\ \(\((?P=srctype)\*\)(?P=global)\)\->(?P=head)\ =\ (?P=object);\ if\ \(\(\((?P=srctype)\*\)(?P=global)\)\->(?P<tail>[A-Za-z_]\w*)\ ==\ NULL\)\ \{\ \(\((?P=srctype)\*\)(?P=global)\)\->(?P=tail)\ =\ (?P=object);\ \}\ (?P=call)\((?P=state),\ (?P=global)\);"##;
const BUFFER: &str = r##"\bM2C_UNK (?P<base>sp[0-9A-Fa-f]+); s8 (?P<end>sp[0-9A-Fa-f]+); (?P<lead>void \*[A-Za-z_]\w*; [^{}]+; )(?P=end) = 0; (?P<write>[A-Za-z_]\w*)\(&(?P=base), &[A-Za-z_]\w*, M2C_FIELD\(&[A-Za-z_]\w*, u8 \*, (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\)\); (?P<read>[A-Za-z_]\w*)\([A-Za-z_]\w*, M2C_FIELD\([A-Za-z_]\w*, s16 \*, (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\), M2C_FIELD\([A-Za-z_]\w*, s16 \*, (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\), &(?P=base)\);"##;
const INTERPOLATION: &str = r##"\b(?P<value>[A-Za-z_]\w*) = (?P<load>M2C_FIELD\([A-Za-z_]\w*, f32 \*, (?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*\)); (?:[A-Za-z_]\w* = |(?P<store>(?P=load) = \(f32\) \())(?P<rhs>\(\((?:\d+\.\d+f) - (?P=value)\) \* (?:\d+\.\d+f)\) \+ (?P=value))(?(store)\));"##;
const INDEXED_START: &str = r##"s32 (?P<offset>[A-Za-z_]\w*); (?P=offset) = (?P<index>[A-Za-z_]\w*) \* (?P<stride>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*); "##;
const INDEXED_STORE: &str = r##"\*\(&(?P<global>[A-Za-z_]\w*) \+ (?P<offset>[A-Za-z_]\w*)\) = M2C_FIELD\((?P<source>[A-Za-z_]\w*), s32 \*, (?P<field>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\);"##;
const INDEXED_TARGET: &str = r##"lui \$v1, %hi\((?P<index>[A-Za-z_]\w*)\)\nlw \$v1, %lo\((?P=index)\)\(\$v1\)\nlw \$a1, \d+\(\$a0\)\nsll \$v0, \$v1, 1\naddu \$v0, \$v0, \$v1\nsll \$v0, \$v0, 3\n"##;
const INDEXED_RELOC: &str = r##"lui \$at, %hi\((?P<global>[A-Za-z_]\w*)\)\naddu \$at, \$at, \$v0\n(?:jr \$ra\n)?sw \$[av][01], %lo\((?P=global)\)\(\$at\)"##;
const NARROW_TARGET: &str = r##"lhu (?P<value>\$[a-z0-9]+), \(\$a0\)\nlw (?P<old>\$[a-z0-9]+), (?P<field>\d+)\((?P<record>\$[a-z0-9]+)\)\nbeq (?P=old), (?P=value), \d+\nnop\nsw (?P=value), (?P=field)\((?P=record)\)(?:\n[^\n]+){8,11}\nsb (?P=value), [^\n]+\(\$[a-z0-9]+\)"##;
const COPY_TARGET: &str = r##"addiu \$sp, \$sp, -8\nblez \$a2, 40\nmove \$v1, \$zero\nlbu \$v0, \(\$a0\)\naddiu \$a0, \$a0, 1\naddiu \$v1, \$v1, 1\nsb \$v0, \(\$a1\)\nslt \$v0, \$v1, \$a2\nbnez \$v0, 12\naddiu \$a1, \$a1, 1\naddiu \$sp, \$sp, 8\njr \$ra\nnop"##;
const BUFFER_TARGET: &str = r##"addiu \$a0, \$sp, (?P<base>\d+)\nlui \$a1, %hi\((?P<format>[A-Za-z_]\w*)\)\naddiu \$a1, \$a1, %lo\((?P=format)\)\njal (?P<write>[A-Za-z_]\w*)\nsb \$zero, (?P<end>\d+)\(\$sp\)\nlh \$a1, \d+\(\$s0\)\nlh \$a2, \d+\(\$s0\)\nmove \$a0, \$s0\njal (?P<read>[A-Za-z_]\w*)\naddiu \$a3, \$sp, (?P=base)"##;
const RECORD_TARGET: &str = r##"jal (?P<call>[A-Za-z_]\w*)\naddiu \$a0, \$zero, 1\nlui \$a1, %hi\((?P<global>[A-Za-z_]\w*)\)\nlw \$a1, %lo\((?P=global)\)\(\$a1\)\nlw \$v1, \d+\(\$a1\)\nsw \$v1, \d+\(\$s0\)\nlw \$v1, \(\$a1\)\nsw \$v1, \(\$s0\)\nlw \$v1, (?P<tail>\d+)\(\$a1\)\nbnez \$v1, \d+\nsw \$s0, \(\$a1\)\nsw \$s0, (?P=tail)\(\$a1\)\njal (?P=call)\nmove \$a0, \$v0"##;
const FLOAT_TARGET: &str = r##"lui \$at, \d+\nmtc1 \$at, (?P<constant>\$[a-z0-9]+)\nlwc1 (?P<field>\$[a-z0-9]+), (?P<offset>\d+)\((?P<base>\$[a-z0-9]+)\)\nsub\.s (?P<value>\$[a-z0-9]+), (?P=constant), (?P=field)\nlui \$at, \d+\nori \$at, \$at, \d+\nmtc1 \$at, (?P<scale>\$[a-z0-9]+)\nnop\nmul\.s (?P=value), (?P=value), (?P=scale)\nadd\.s (?P=value), (?P=value), (?P=field)\nswc1 (?P=value), (?P=offset)\((?P=base)\)"##;
const BOUND_TARGET: &str = r##"lui (?P<bound>\$[a-z0-9]+), %hi\((?P<count>[A-Za-z_]\w*)\)\nlw (?P=bound), %lo\((?P=count)\)\((?P=bound)\)\nlui \$a3, %hi\((?P<table>[A-Za-z_]\w*)\)\nlw \$a3, %lo\((?P=table)\)\(\$a3\)\nblez (?P=bound), \d+\nmove \$a1, \$zero\nlw \$a0, (?P<compare>\d+)\(\$a0\)\nlw \$v0, (?P<key>\d+)\(\$a3\)\naddiu \$a1, \$a1, 1\nxor \$v0, \$v0, \$a0\nsltu \$v0, \$zero, \$v0\nnegu \$v0, \$v0\nand \$a2, \$a2, \$v0\nslt \$v0, \$a1, (?P=bound)\nsltu \$v1, \$zero, \$a2\nand \$v0, \$v0, \$v1\nbnez \$v0, \d+\naddiu \$a3, \$a3, (?P<step>\d+)"##;

const REG: &str = r"\$[a-z0-9]+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn fresh(source: &[char], token: &str) -> bool {
    re(&format!(r"\b{token}\b")).search(source, 0).is_none()
}

/// `_replace(part, replacements)`: preserve the draft's formatting outside the matched fragments. `None`: no hits.
fn replace(part: &View, replacements: &[(String, String)]) -> Option<Text> {
    let mut changes = vec![];
    for (fragment, replacement) in replacements {
        let mut pattern = st(&escape(&cs(fragment))).replace(r"\ ", r"\s+");
        let first = fragment.chars().next().unwrap();
        if py_isalnum(first) || first == '_' {
            pattern = format!(r"(?<!\w){pattern}");
        }
        let hits = finditer(&re(&pattern), part.body(), 0, usize::MAX);
        if hits.is_empty() {
            return None;
        }
        for hit in hits {
            changes.push((part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap(), cs(replacement)));
        }
    }
    Some(edit(&part.source, &changes))
}

fn n(m: &Named, k: &str) -> Option<i128> {
    m.s(k).parse().ok()
}

fn narrow(part: &View, draft: &Named, target: &Named, context: &[char]) -> Option<Option<Text>> {
    let saved = "__repair_word";
    if !fresh(context, saved) || integer(draft.g("field"))? != n(target, "field")? {
        return Some(None);
    }
    let value = draft.s("narrow");
    let load = format!("{value} = M2C_FIELD({}, u16 *, 0);", draft.s("input"));
    Some(replace(
        part,
        &[
            (format!("u16 {value};"), format!("u16 {value};\n    u32 {saved};")),
            (load.clone(), format!("{load}\n    {saved} = {value};")),
            (format!("!= {value})"), format!("!= ({saved} = {value}))")),
            (format!("(s32) {value};"), format!("(s32) {saved};")),
            (format!("(s8) {value};"), format!("(s8) {saved};")),
        ],
    ))
}

fn copy(part: &View, name: &[char], draft: &Named) -> Option<Text> {
    let (src, dst, count, index) = (draft.s("input"), draft.s("output"), draft.s("count"), draft.s("index"));
    let signature = format!(r"\bvoid\s+{}\(u8\s*\*{src},\s*u8\s*\*{dst},\s*s32 {count}\)\s*$", st(&escape(name)));
    let groups: Vec<String> = distinct_groups(draft);
    if re(&signature).search(&part.clean[..part.opening], 0).is_none() || groups.len() != 8 {
        return None;
    }
    let body = format!(" s32 {index}; for ({index} = 0; {index} < {count}; {index}++) {{ *{dst}++ = *{src}++; }} ");
    let mut out = part.source[..part.opening + 1].to_vec();
    out.extend(cs(&body));
    out.extend_from_slice(&part.source[part.end - 1..]);
    Some(out)
}

/// `set(draft.groupdict().values())`, without the names that did not take part.
fn distinct_groups(m: &Named) -> Vec<String> {
    let mut v: Vec<String> = m.names.keys().map(|k| m.s(k)).collect();
    v.sort();
    v.dedup();
    v
}

fn buffer(part: &View, draft: &Named, target: &Named, context: &[char]) -> Option<Option<Text>> {
    let hex = |k: &str| i128::from_str_radix(&draft.s(k)[2..], 16).ok();
    let (base, end) = (hex("base")?, hex("end")?);
    let new = "__repair_text";
    let count = |k: &str| re(&format!(r"\b{}\b", draft.s(k))).find_all(part.body()).len();
    if end - base != 4 || base != n(target, "base")? || end != n(target, "end")? || ["write", "read"].iter().any(|k| draft.g(k) != target.g(k))
        || !fresh(context, new) || count("base") != 3 || count("end") != 2
    {
        return Some(None);
    }
    let (b, e) = (draft.s("base"), draft.s("end"));
    Some(replace(
        part,
        &[(format!("M2C_UNK {b}; s8 {e};"), format!("s8 {new}[5];")), (format!("{e} = 0;"), format!("{new}[4] = 0;")), (format!("&{b}"), new.to_string())],
    ))
}

fn record(part: &View, draft: &Named, target: &Named, context: &[char]) -> Option<Text> {
    let local = "__repair_record";
    let root = draft.s("global");
    if root != target.s("global") || draft.g("call") != target.g("call") || !fresh(context, local)
        || re(&format!(r"\bextern void\s*\*{root}\s*;")).search(context, 0).is_none()
        || re(&format!(r"\b{root}\b")).find_all(part.body()).len() != 6
    {
        return None;
    }
    let (state, call) = (draft.s("state"), draft.s("call"));
    let first = format!("{state} = {call}(1);");
    let decl = format!("s32 {state};");
    replace(
        part,
        &[
            (decl.clone(), format!("void *{local};\n    {decl}")),
            (first.clone(), format!("{first}\n    {local} = {root};")),
            (format!("*){root})"), format!("*){local})")),
            (format!("{state}, {root})"), format!("{state}, {local})")),
        ],
    )
}

fn interpolation(part: &View, draft: &Named, target: &Named) -> Option<Option<Text>> {
    let load = draft.s("load");
    let load_t = cs(&load);
    let offset = search(&format!(r", ({NUMBER})\)$"), 0, &load_t, 0);
    let Some(offset) = offset else { return Some(None) };
    let off_text = {
        let (a, b) = (offset.m[2].unwrap(), offset.m[3].unwrap());
        &load_t[a..b]
    };
    if integer(off_text)? != n(target, "offset")? {
        return Some(None);
    }
    let whole_text = &draft.text[draft.whole().0..draft.whole().1];
    let whole = st(&escape(whole_text)).replace(r"\ ", r"\s+");
    let Some(assignment) = search(&format!(r"(?<!\w){whole}"), 0, part.body(), 0) else { return Some(None) };
    let (rs, _) = draft.span("rhs");
    let prefix = &whole_text[..rs - draft.whole().0];
    let prefix = st(&escape(prefix)).replace(r"\ ", r"\s+");
    let (a_start, a_end) = assignment.whole();
    let matched = &part.body()[a_start..a_end];
    let Some(rhs) = re(&prefix).match_at(matched, 0) else { return Some(None) };
    let start = part.opening + 1 + a_start + rhs[1].unwrap();
    let end = part.opening + 1 + a_end;
    let value = draft.s("value");
    let expression = super::csource::sub(&re(&format!(r"\b{value}\b")), slice(&part.source, start, end), &cs(&format!("({load})")));
    let mut out = part.source[..start].to_vec();
    out.extend(expression);
    out.extend_from_slice(&part.source[end..]);
    Some(Some(out))
}

fn indexed(part: &View, name: &[char], body: &[char], target: &[char], evidence: &Named) -> Option<Option<Text>> {
    let Some(start) = fullmatch_prefix(INDEXED_START, body) else { return Some(None) };
    if start.s("index") != evidence.s("index") || integer(start.g("stride"))? != 24 {
        return Some(None);
    }
    let rest = &body[start.whole().1..];
    let stores = split_semicolon(rest);
    if stores.len() != 4 {
        return Some(None);
    }
    let mut drafts = vec![];
    for store in &stores {
        let mut s = store.to_vec();
        while s.last() == Some(&';') {
            s.pop();
        }
        s.push(';');
        let Some(d) = fullmatch(INDEXED_STORE, 0, &s) else { return Some(None) };
        drafts.push((d.s("global"), d.s("source"), d.s("offset"), d.s("field")));
    }
    let reloc = super::rx(&[&cs(INDEXED_RELOC)], 0);
    let globals: Vec<String> = reloc.find_all(target).iter().map(|m| st(&target[m[2 * reloc.names["global"]].unwrap()..m[2 * reloc.names["global"] + 1].unwrap()])).collect();
    let mut fields = vec![];
    for m in re(r"lw \$[av][01], (\d+)\(\$a0\)").find_all(target) {
        fields.push(integer(&target[m[2].unwrap()..m[3].unwrap()])?);
    }
    let head = &part.clean[..part.opening];
    let signature = search(&format!(r"\bvoid\s+{}\(void \*({IDENT})\)\s*$", st(&escape(name))), 0, head, 0);
    let Some(signature) = signature else { return Some(None) };
    let sig_arg = st(&head[signature.m[2].unwrap()..signature.m[3].unwrap()]);
    let mut set = globals.clone();
    set.sort();
    set.dedup();
    let mut draft_fields = vec![];
    for d in &drafts {
        draft_fields.push(integer(&cs(&d.3))?);
    }
    if set.len() != 4 || drafts.iter().map(|d| d.0.clone()).collect::<Vec<_>>() != globals || draft_fields != fields
        || drafts.iter().any(|d| (d.1.as_str(), d.2.as_str()) != (sig_arg.as_str(), start.s("offset").as_str()))
        || globals.iter().any(|g| re(&format!(r"\bextern M2C_UNK {g}\s*;")).search(head, 0).is_none())
    {
        return Some(None);
    }
    let mut fixed = body[..start.whole().1].to_vec();
    let parts: Vec<String> = drafts
        .iter()
        .map(|d| format!("*(s32 *)((u8 *)&{} + {}) = M2C_FIELD({}, s32 *, {});", d.0, start.s("offset"), d.1, d.3))
        .collect();
    fixed.extend(cs(&parts.join(" ")));
    let mut out = part.source[..part.opening + 1].to_vec();
    out.push(' ');
    out.extend(fixed);
    out.push(' ');
    out.extend_from_slice(&part.source[part.end - 1..]);
    Some(Some(out))
}

/// `pattern.match(text)` (anchored at the start only).
fn fullmatch_prefix<'a>(pattern: &str, text: &'a [char]) -> Option<Named<'a>> {
    let r = super::rx(&[&cs(pattern)], 0);
    let m = r.match_at(text, 0)?;
    Some(Named { text, m, names: r.names.clone() })
}

/// `text.split('; ')`.
fn split_semicolon(text: &[char]) -> Vec<&[char]> {
    let mut out = vec![];
    let (mut last, mut i) = (0, 0);
    while i + 2 <= text.len() {
        if text[i] == ';' && text[i + 1] == ' ' {
            out.push(&text[last..i]);
            i += 2;
            last = i;
        } else {
            i += 1;
        }
    }
    out.push(&text[last..]);
    out
}

fn bound(part: &View, draft: &Named, target: &Named, context: &[char]) -> Option<Option<Text>> {
    let bound = "__repair_count";
    if !fresh(context, bound) || draft.g("count") == draft.g("table") {
        return Some(None);
    }
    for key in ["key", "compare", "step"] {
        if integer(draft.g(key))? != n(target, key)? {
            return Some(None);
        }
    }
    let load = format!("M2C_FIELD(&{}, s32 *, {})", draft.s("count"), draft.s("offset"));
    let decl = format!("s32 {};", draft.s("index"));
    let cursor = format!("{} = M2C_FIELD", draft.s("cursor"));
    Some(replace(
        part,
        &[
            (decl.clone(), format!("s32 {bound};\n    {decl}")),
            (cursor.clone(), format!("{bound} = {load};\n    {cursor}")),
            (load, bound.to_string()),
        ],
    ))
}

type Row = (Text, Text, Text);

/// `variants(source, name, header, rows)`: `[(family, new_source)]`; `rows` are `(tag, left, right)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    if !(14..=72).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<(Text, Text)> = vec![];
    for (tag, left, right) in rows {
        if tag != &[' '] {
            let mut p = normalized_integer_lines(&[left.clone(), right.clone()])?;
            let r = p.pop().unwrap();
            changes.push((p.pop().unwrap(), r));
        }
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    part.end = end;
    let body = words(part.body());
    let has = |l: &str, r: &str| changes.iter().any(|(a, b)| *a == cs(l) && *b == cs(r));
    let mut context = source.to_vec();
    context.extend_from_slice(header);
    let reg_andi = format!(r"andi {REG}, {REG}, 65535");

    let narrow_target = search(NARROW_TARGET, 0, &target, 0);
    let draft_narrow = narrow_target.as_ref().and_then(|_| fullmatch(NARROW, 0, &body));
    let copy_target = fullmatch(COPY_TARGET, 0, &target);
    if let (Some(ev), Some(d)) = (&narrow_target, &draft_narrow) {
        if changes.iter().any(|(l, r)| l.is_empty() && super::pattern_repairs::re(&format!("(?:{reg_andi})\\Z")).match_at(r, 0).is_some()) {
            return Some(finish("measured_narrow_word_carrier", narrow(&part, d, ev, &context)?));
        }
    }
    if copy_target.is_some() {
        if let Some(d) = fullmatch(COPY, 0, &body) {
            if has("", "jr $ra") && has("jr $ra", "") {
                return Some(finish("measured_guarded_byte_copy", copy(&part, name, &d)));
            }
        }
    }
    if let Some(ev) = search(BUFFER_TARGET, 0, &target, 0) {
        if let Some(d) = fullmatch(BUFFER, 0, &body) {
            if has(&format!("addiu $a0, $sp, {}", ev.s("base")), "") && has(&format!("sb $zero, {}($sp)", ev.s("end")), &format!("addiu $a0, $sp, {}", ev.s("base"))) {
                return Some(finish("measured_terminated_stack_buffer", buffer(&part, &d, &ev, &context)?));
            }
        }
    }
    if let Some(ev) = search(RECORD_TARGET, 0, &target, 0) {
        if let Some(d) = fullmatch(RECORD, 0, &body) {
            if has("", &format!("lui $a1, %hi({})", ev.s("global"))) && has("", &format!("lw $a1, %lo({})($a1)", ev.s("global"))) {
                return Some(finish("measured_call_record_carrier", record(&part, &d, &ev, &context)));
            }
        }
    }
    if let Some(ev) = search(FLOAT_TARGET, 0, &target, 0) {
        if let Some(d) = search(INTERPOLATION, 0, &body, 0) {
            let load = format!("lwc1 {}, {}({})", ev.s("field"), ev.s("offset"), ev.s("base"));
            if has("", &load) && has(&load, "nop") {
                return Some(finish("measured_float_interpolation_load", interpolation(&part, &d, &ev)?));
            }
        }
    }
    if let Some(ev) = fullmatch_prefix(INDEXED_TARGET, &target) {
        let last: Text = super::csource::splitlines(&target).last().map(|l| l.to_vec()).unwrap_or_default();
        let last_s = st(&last);
        if has("sll $v0, $v0, 3", "sll $v0, $v0, 5") && has("", &last_s) && has(&last_s, "nop") {
            return Some(finish("measured_indexed_byte_stores", indexed(&part, name, &body, &target, &ev)?));
        }
    }
    if let Some(ev) = search(BOUND_TARGET, 0, &target, 0) {
        if let Some(d) = fullmatch(BOUND, 0, &body) {
            let pat = format!("(?:move {}, {REG})\\Z", st(&escape(ev.g("bound"))));
            let rg = re(&pat);
            if changes.iter().any(|(l, r)| l.is_empty() && rg.match_at(r, 0).is_some()) {
                return Some(finish("measured_cached_loop_bound", bound(&part, &d, &ev, &context)?));
            }
        }
    }
    Some(vec![])
}

fn finish(family: &str, fixed: Option<Text>) -> Vec<(String, Text)> {
    match fixed {
        Some(f) if !f.is_empty() => vec![(family.to_string(), f)],
        _ => vec![],
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_carriers.variants" => {
            if a[..3].iter().any(|x| *x == "none") || !a[3].starts_with('[') {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .into_iter()
                .map(|r| {
                    let it = items(r);
                    (text(it[0]), text(it[1]), text(it[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
