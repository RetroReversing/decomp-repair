//! measured_kmc_call_setup.py: recover KMC drafts with incorrect setup around an otherwise matching call.
//! `dispatch` answers `ni` for non-string rows/arguments, a `normalized_integer_lines` hand-back, or an integer the port cannot hold.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, py_int, re, re_m, slice, span};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Rows = [(Text, Text, Text)];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn pat(p: &str) -> Regex {
    re(&p.replace("@I", IDENT).replace("@N", NUMBER))
}
fn pat_m(p: &str) -> Regex {
    re_m(&p.replace("@I", IDENT).replace("@N", NUMBER))
}
fn count(word: &[char], text: &[char]) -> usize {
    re(&format!(r"\b{}\b", st(word))).find_all(text).len()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
/// The text of group `k`, which must have taken part.
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    group(t, m, k)
}
fn pair(l: &str, r: &str) -> (Text, Text) {
    (cs(l), cs(r))
}

/// `variants(source, name, header, rows)`. `None`: a Python exception or a value the port cannot decide.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &Rows) -> Option<Vec<(String, Text)>> {
    if !(34..=120).contains(&rows.len()) {
        return Some(vec![]);
    }
    let mut changed: Vec<(Text, Text)> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changed.push((n[0].clone(), n[1].clone()));
        }
    }
    if changed.is_empty() {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let has = |l: &str, r: &str| changed.contains(&pair(l, r));
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    part.end = end;
    let t = &target[..];
    let (family, fixed): (&str, Option<Text>);
    let mask_tail = pat(r"move \$a0, \$s2\njal (?P<call>@I)\nmove \$a1, \$zero\nandi \$v0, \$s1, (?P<mask>\d+)\nbeqz \$v0, \d+\nmove \$a0, \$s2\nj (?P<name>@I)\+\d+\naddiu \$a1, \$zero, 1\nmove \$a1, \$zero\njal (?P=call)\nnop").search(t, 0);
    let keep_context = pat(r"addiu \$sp, \$sp, -24\nsw \$ra, 16\(\$sp\)\nlw \$v0, (?P<record>\d+)\(\$a0\)\nlw \$v1, (?P<first>\d+)\(\$v0\)\nlw \$a3, (?P<second>\d+)\(\$v0\)\nsubu \$v1, \$v1, \$a3\nmult \$a1, \$v1\nmflo \$v1\nlui \$v0, 20971\nori \$v0, \$v0, 34079\n(?:[^\n]+\n)*?lw \$v0, (?P=record)\(\$a0\)\njal (?P<call>@I)\nlw \$a1, (?P<field>\d+)\(\$v0\)\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24\Z");
    let global_target = pat(r"lw \$v1, \(\$s1\)\nlhu \$v0, (?P<halfword>\d+)\(\$v1\)\nlui \$a0, %hi\((?P<global>@I)\)\nlw \$a0, %lo\((?P=global)\)\(\$a0\)\nmove \$s0, \$zero\naddiu \$v0, \$v0, -(?P<delta>\d+)\nsh \$v0, (?P=halfword)\(\$v1\)\nlw \$a2, (?P<field>\d+)\(\$a0\)\naddiu \$a1, \$zero, (?P<second>\d+)\njal (?P<call>@I)\naddiu \$a0, \$zero, (?P<first>\d+)");
    let loop_target = pat(r"jal (?P<prepare>@I)\nmove \$a0, \$zero\nandi \$a2, \$s0, 255\nmove \$a0, \$a2\nmove \$a1, \$a2\njal (?P<call>@I)\naddiu \$a3, \$zero, 1\naddiu \$s0, \$s0, 1\nandi \$v0, \$s0, 65535\nbeqz \$v0, \d+\nandi \$a2, \$s0, 255");
    let event_target = pat(r"addiu \$a0, \$s4, (?P<queue>\d+)\naddiu \$a1, \$sp, (?P<record>\d+)\nmove \$a2, \$s5\naddiu \$v0, \$zero, (?P<tag>\d+)\nsh \$v0, (?P=record)\(\$sp\)\njal (?P<call>@I)\nsw \$s3, (?P<payload>\d+)\(\$sp\)");
    if let Some(hit) = mask_tail.as_ref().filter(|h| g(t, h, 3) == name && has(&format!("andi $v0, $s1, {}", st(g(t, h, 2))), "")) {
        family = "measured_mask_at_final_call";
        fixed = mask(&part, t, hit)?;
    } else if let Some(hit) = keep_context
        .match_at(t, 0)
        .filter(|h| has("", "move $a3, $a1") && has(&format!("lw $a1, {}($v0)", st(g(t, h, 5))), &format!("lw $a0, {}($v0)", st(g(t, h, 5)))))
    {
        family = "measured_keep_first_call_argument";
        fixed = keep_context_fix(&part, name, header, t, &hit)?;
    } else if let Some(hit) = global_target.search(t, 0).filter(|h| {
        let sh = format!("sh $v0, {}($v1)", st(g(t, h, 1)));
        has(&sh, "") && has("", &sh)
    }) {
        family = "measured_global_pointer_before_update";
        fixed = global_fix(&part, header, t, &hit)?;
    } else if changed.iter().all(|c| *c == pair("andi $a2, $s0, 255", "move $a2, $zero")) && loop_target.search(t, 0).is_some() {
        let hit = loop_target.search(t, 0).unwrap();
        family = "measured_repeated_call_byte_mask";
        fixed = loop_byte(&part, t, &hit)?;
    } else if let Some(hit) = event_target.search(t, 0) {
        let n = normalized_integer_lines(&[rows[0].1.clone(), rows[0].2.clone()])?;
        let frame = re(r"addiu \$sp, \$sp, -(\d+)\Z");
        let padding = match (frame.match_at(&n[0], 0), frame.match_at(&n[1], 0)) {
            (Some(w), Some(tr)) => py_int(g(&n[0], &w, 1), 10)? - py_int(g(&n[1], &tr, 1), 10)?,
            _ => 0,
        };
        if padding != 8 || !has(&format!("sw $s3, {}($sp)", st(g(t, &hit, 5))), "") {
            return Some(vec![]);
        }
        family = "measured_delayed_stack_record_payload";
        fixed = event_fix(&part, name, header, t, &hit, padding)?;
    } else {
        return Some(vec![]);
    }
    Some(match fixed {
        Some(f) if !f.is_empty() => vec![(family.to_string(), f)],
        _ => vec![],
    })
}

fn same_int(a: &[char], b: &[char]) -> Option<bool> {
    Some(integer(a)? == py_int(b, 10)?)
}

fn mask(part: &View, t: &[char], target: &[Option<usize>]) -> Option<Option<Text>> {
    let body = part.body();
    let draft_re = pat_m(r"(?P<first>^[ \t]*(?P<test>@I) = (?P<value>@I) & (?P<mask>@N);)\s*if \((?P=value) & @N\) \{[^{}]+?(?P<second>^[ \t]*(?P=test) = (?P=value) & (?P=mask);)\s*\}\s*(?P<tail>if \((?P=test) != 0\) \{\s*(?P<arg>@I) = 1;\s*(?P<call>@I)\((?P<context>@I), (?P=arg)\);\s*\}\s*else\s*\{\s*(?P=arg) = 0;\s*(?P=call)\((?P=context), (?P=arg)\);\s*\})");
    let Some(d) = draft_re.search(body, 0) else { return Some(None) };
    // groups: first=1 test=2 value=3 mask=4 second=5 tail=6 arg=7 call=8 context=9
    if !same_int(g(body, &d, 4), g(t, target, 2))? || g(body, &d, 8) != g(t, target, 1) {
        return Some(None);
    }
    let removed = [g(body, &d, 1), g(body, &d, 5), g(body, &d, 6)].join(&' ');
    for key in [7, 2] {
        let word = g(body, &d, key);
        if count(word, body) != count(word, &removed) + 1 {
            return Some(None);
        }
    }
    let tail_start = span(&d, 6).0;
    let line = body[..tail_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = &body[line..tail_start];
    if !super::csource::strip(indent).is_empty() {
        return Some(None);
    }
    let call = cat(&[g(body, &d, 8), &cs("("), g(body, &d, 9)]);
    let ind = st(indent);
    let tail = format!(
        "if ({} & {}) {{\n{ind}    {}, 1);\n{ind}}} else {{\n{ind}    {}, 0);\n{ind}}}",
        st(g(body, &d, 3)),
        st(g(body, &d, 4)),
        st(&call),
        st(&call)
    );
    let start = part.opening + 1;
    let edits = [(1, vec![]), (5, vec![]), (6, cs(&tail))]
        .iter()
        .map(|(k, r): &(usize, Text)| (start + span(&d, *k).0, start + span(&d, *k).1, r.clone()))
        .collect::<Vec<_>>();
    Some(Some(edit(&part.source, &edits)))
}

fn keep_context_fix(part: &View, name: &[char], header: &[char], t: &[char], target: &[Option<usize>]) -> Option<Option<Text>> {
    let body = part.body();
    let draft_re = pat(r"(?P<base>@I) = M2C_FIELD\((?P<context>@I), void \*\*, (?P<record>@N)\);\s*(?P<save>(?P<value>@I) = M2C_FIELD\((?P=base), s32 \*, (?P<second>@N)\);)\s*(?P<obj>@I) = M2C_FIELD\((?P=context), void \*\*, @N\);\s*M2C_FIELD\((?P=obj), s32 \*, @N\) = \(s32\) \(\(\(@I \* \((?P<read>M2C_FIELD\((?P=base), s32 \*, (?P<first>@N)\)) - (?P=value)\)\) / 100\) \+ (?P=value)\);");
    // groups: base=1 context=2 record=3 save=4 value=5 second=6 obj=7 read=8 first=9
    let local = cs("__repair_first_value");
    let Some(d) = draft_re.search(body, 0) else { return Some(None) };
    let both = cat(&[&part.clean, &blank(header)]);
    let call = g(t, target, 4);
    if find_sub(&both, &local) || name == call {
        return Some(None);
    }
    // target groups: record=1 first=2 second=3
    for (dk, tk) in [(3, 1), (9, 2), (6, 3)] {
        if !same_int(g(body, &d, dk), g(t, target, tk))? {
            return Some(None);
        }
    }
    let before = slice(&part.clean, 0, part.opening);
    let prototype = re(&format!(r"\b(?:M2C_UNK|void|s32)\s+{}\((s32, void \*, s32)\);", st(call))).search(before, 0);
    let sig = re(&format!(r"\bvoid\s+{}\(void \*{}, s32 {IDENT}\)\s*$", st(&escape(name)), st(g(body, &d, 2)))).search(before, 0);
    let invoke = re(&format!(
        r"\b{}\((?P<field>M2C_FIELD\(M2C_FIELD\({}, void \*\*, {}\), s32 \*, (?P<offset>{NUMBER})\)), {}, {}\);\s*$",
        st(call),
        st(g(body, &d, 2)),
        st(g(body, &d, 3)),
        st(g(body, &d, 7)),
        st(g(body, &d, 5))
    ))
    .search(body, 0);
    let (Some(prototype), Some(_sig), Some(invoke)) = (prototype, sig, invoke) else { return Some(None) };
    if !same_int(g(body, &invoke, 2), g(t, target, 5))? || count(call, &both) != 2 {
        return Some(None);
    }
    let start = part.opening + 1;
    let save = start + span(&d, 4).0;
    let (rs, re_) = span(&d, 8);
    let ps = span(&prototype, 1);
    let call_text = format!(
        "{}({}, {});\n",
        st(call),
        st(g(body, &d, 2)),
        st(g(body, &invoke, 1))
    );
    Some(Some(edit(
        &part.source,
        &[
            (ps.0, ps.1, cs("void *, s32")),
            (start, start, cs(&format!("\n    s32 {};", st(&local)))),
            (save, save, cs(&format!("{} = {};\n    ", st(&local), st(g(body, &d, 8))))),
            (start + rs, start + re_, local.clone()),
            (start + invoke[0].unwrap(), start + invoke[1].unwrap(), cs(&call_text)),
        ],
    )))
}

fn find_sub(hay: &[char], needle: &[char]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn global_fix(part: &View, header: &[char], t: &[char], target: &[Option<usize>]) -> Option<Option<Text>> {
    let body = part.body();
    let draft_re = pat_m(r"(?P<base>@I) = M2C_FIELD\(@I, void \*\*, 0\);\s*(?P<insert>^[ \t]*)@I = 0;\s*M2C_FIELD\((?P=base), u16 \*, (?P<halfword>@N)\) = \(u16\) \(M2C_FIELD\((?P=base), u16 \*, (?P=halfword)\) - (?P<delta>@N)\);\s*(?P<call>@I)\((?P<first>@N), (?P<second>@N), M2C_FIELD\((?P<global>@I), s32 \*, (?P<field>@N)\)\);");
    // groups: base=1 insert=2 halfword=3 delta=4 call=5 first=6 second=7 global=8 field=9
    // target groups: halfword=1 global=2 delta=3 field=4 second=5 call=6 first=7
    let local = cs("__repair_global_base");
    let Some(d) = draft_re.search(body, 0) else { return Some(None) };
    let both = cat(&[&part.clean, &blank(header)]);
    if find_sub(&both, &local) || g(body, &d, 8) != g(t, target, 2) || g(body, &d, 5) != g(t, target, 6) {
        return Some(None);
    }
    for (dk, tk) in [(3, 1), (4, 3), (9, 4), (6, 7), (7, 5)] {
        if !same_int(g(body, &d, dk), g(t, target, tk))? {
            return Some(None);
        }
    }
    let extern_re = re(&format!(r"\bextern void\s*\*{}\s*;", st(g(t, target, 2))));
    if extern_re.search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Some(None);
    }
    let start = part.opening + 1;
    let insert = start + span(&d, 2).1;
    let gl = span(&d, 8);
    Some(Some(edit(
        &part.source,
        &[
            (start, start, cs(&format!("\n    void *{};", st(&local)))),
            (insert, insert, cs(&format!("{} = {};\n{}", st(&local), st(g(body, &d, 8)), st(g(body, &d, 2))))),
            (start + gl.0, start + gl.1, local.clone()),
        ],
    )))
}

fn event_fix(part: &View, name: &[char], header: &[char], t: &[char], target: &[Option<usize>], padding: i128) -> Option<Option<Text>> {
    let body = part.body();
    let draft_re = pat(r"(?P<tagvar>sp[\dA-Fa-f]+) = (?P<tag>@N);\s*(?P<data>sp[\dA-Fa-f]+) = (?P<input>@I);\s*(?P<call>@I)\((?P<queue>@I) \+ (?P<delta>@N), &(?P=tagvar), (?P<delay>@I)\);\s*$");
    // groups: tagvar=1 tag=2 data=3 input=4 call=5 queue=6 delta=7 delay=8
    // target groups: queue=1 record=2 tag=3 call=4 payload=5
    let record = cs("__repair_event");
    let Some(d) = draft_re.search(body, 0) else { return Some(None) };
    let both = cat(&[&part.clean, &blank(header)]);
    if find_sub(&both, &record) {
        return Some(None);
    }
    let (tagvar, data) = (g(body, &d, 1), g(body, &d, 3));
    let head = re(&format!(r"\s*s16 {};\s*void \*{};", st(tagvar), st(data))).match_at(body, 0);
    let sig = re(&format!(
        r"\bvoid\s+{}\(void \*{}, void \*{}, s32 {}\)\s*$",
        st(&escape(name)),
        st(g(body, &d, 6)),
        st(g(body, &d, 4)),
        st(g(body, &d, 8))
    ))
    .search(slice(&part.clean, 0, part.opening), 0);
    let (Some(head), Some(_)) = (head, sig) else { return Some(None) };
    if g(body, &d, 5) != g(t, target, 4)
        || !same_int(g(body, &d, 2), g(t, target, 3))?
        || !same_int(g(body, &d, 7), g(t, target, 1))?
        || py_int(&tagvar[2..], 16)? != py_int(g(t, target, 2), 10)?
        || py_int(&data[2..], 16)? != py_int(g(t, target, 5), 10)?
        || py_int(g(t, target, 2), 10)? + 4 != py_int(g(t, target, 5), 10)?
        || count(tagvar, body) != 3
        || count(data, body) != 2
    {
        return Some(None);
    }
    let start = part.opening + 1;
    let mut context = part.source.clone();
    context.push('\n');
    context.extend_from_slice(header);
    for field in ["event_tag", "event_payload", "event_tail"] {
        if re_m(&format!(r"^\s*#\s*define\s+{field}\b")).search(&context, 0).is_some() {
            return Some(None);
        }
    }
    let rec = st(&record);
    let fixed = format!(
        "{rec}.event_tag = {};\n    {rec}.event_payload = {};\n    {}({} + {}, (s16 *) &{rec}, {});\n",
        st(g(body, &d, 2)),
        st(g(body, &d, 4)),
        st(g(body, &d, 5)),
        st(g(body, &d, 6)),
        st(g(body, &d, 7)),
        st(g(body, &d, 8))
    );
    let whole = (d[0].unwrap(), d[1].unwrap());
    Some(Some(edit(
        &part.source,
        &[
            (start, start + head[1].unwrap(), cs(&format!("\n    struct {{ s16 event_tag; void *event_payload; s32 event_tail[{}]; }} {rec};", padding.div_euclid(4)))),
            (start + whole.0, start + whole.1, cs(&fixed)),
        ],
    )))
}

fn loop_byte(part: &View, t: &[char], target: &[Option<usize>]) -> Option<Option<Text>> {
    let body = part.body();
    let draft_re = pat_m(r"(?P<prepare>@I)\(0\);\s*(?P<first>^[ \t]*(?P<byte>@I) = 0 & (?P<mask>@N);\n)\s*do \{\n(?P<indent>[ \t]+)(?P<call>@I)\((?P=byte), (?P=byte), (?P=byte), 1\);\s*(?P<index>@I) \+= 1;\n(?P<last>[ \t]*(?P=byte) = (?P=index) & (?P=mask);\n)\s*\} while \(!\((?P=index) & (?P<stop>@N)\)\);");
    // groups: prepare=1 first=2 byte=3 mask=4 indent=5 call=6 index=7 last=8 stop=9
    // target groups: prepare=1 call=2
    let Some(d) = draft_re.search(body, 0) else { return Some(None) };
    if g(body, &d, 1) != g(t, target, 1) || g(body, &d, 6) != g(t, target, 2) || integer(g(body, &d, 4))? != 255 || integer(g(body, &d, 9))? != 65535 {
        return Some(None);
    }
    let (index, byte) = (g(body, &d, 7), g(body, &d, 3));
    let lead = slice(body, 0, d[0].unwrap());
    if index == byte
        || re(&format!(r"\bs32 {};", st(index))).search(lead, 0).is_none()
        || count(index, body) != 5
        || count(byte, body) != 6
        || re(&format!(r"\b{} = 0;", st(index))).search(lead, 0).is_none()
        || re(r"\b(?:goto|volatile|asm)\b").search(body, 0).is_some()
    {
        return Some(None);
    }
    let start = part.opening + 1;
    let insert = start + span(&d, 5).0;
    let (f, l) = (span(&d, 2), span(&d, 8));
    let line = format!("{}{} = {} & {};\n", st(g(body, &d, 5)), st(byte), st(index), st(g(body, &d, 4)));
    Some(Some(edit(
        &part.source,
        &[(start + f.0, start + f.1, vec![]), (insert, insert, cs(&line)), (start + l.0, start + l.1, vec![])],
    )))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "measured_kmc_call_setup.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 4 || !a[3].starts_with('[') {
                return Some("ni".into());
            }
            let (Some(source), Some(fname), Some(header)) = (str_arg(a[0], ffi), str_arg(a[1], ffi), str_arg(a[2], ffi)) else {
                return Some("ni".into());
            };
            let mut rows = vec![];
            for row in items(a[3]) {
                if !row.starts_with('[') {
                    return Some("ni".into());
                }
                let parts = items(row);
                if parts.len() != 3 {
                    return Some("ni".into());
                }
                let (Some(m), Some(l), Some(r)) = (str_arg(parts[0], ffi), str_arg(parts[1], ffi), str_arg(parts[2], ffi)) else {
                    return Some("ni".into());
                };
                rows.push((m, l, r));
            }
            Some(match variants(&source, &fname, &header, &rows) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
