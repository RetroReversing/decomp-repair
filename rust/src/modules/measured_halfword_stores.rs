//! measured_halfword_stores.py: KMC halfword stores that share a value across a guarded exit.
//! `variants(source, name, rows, resolve)`: `resolve` is Python's optional callable symbol -> address, here an `Option<&dyn Fn>`.
//! `None` result (`ni`): a hexadecimal operand with a non-ASCII digit in `normalized_integer_lines`, or a number beyond an `i128`.
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::measured_indirect_self_call::Resolve;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

/// `variants(source, name, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    if rows.len() != 28 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let joined: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let triple = re(&format!(
        r"(?:lui \$v1, %hi\((?P<gate>{IDENT})\)\nlw \$v1, %lo\((?P=gate)\)\(\$v1\)\naddiu \$v0, \$zero, (?P<mode>\d+)\nbne \$v1, \$v0, 64\nnop\nlui \$v0, %hi\((?P<state>{IDENT})\)\nlw \$v0, %lo\((?P=state)\)\(\$v0\)\nlhu \$v0, (?P<status>\d+)\(\$v0\)\nbne \$v0, \$v1, 64\naddiu \$v0, \$zero, (?P<value>\d+)\nlui \$at, %hi\((?P<destone>{IDENT})\)\nsh \$v0, %lo\((?P=destone)\)\(\$at\)\nlui \$at, %hi\((?P<desttwo>{IDENT})\)\nsh \$v0, %lo\((?P=desttwo)\)\(\$at\)\nj (?P<name>{IDENT})\+92\nnop\nlw \$v0, (?P<one>\d+)\(\$a0\)\nlui \$at, %hi\((?P=destone)\)\nsh \$v0, %lo\((?P=destone)\)\(\$at\)\nlw \$v0, (?P<two>\d+)\(\$a0\)\nlui \$at, %hi\((?P=desttwo)\)\nsh \$v0, %lo\((?P=desttwo)\)\(\$at\)\nlw \$v0, (?P<three>\d+)\(\$a0\)\nlui \$at, %hi\((?P<destthree>{IDENT})\)\nsh \$v0, %lo\((?P=destthree)\)\(\$at\)\njr \$ra\nnop)\Z"
    ));
    let Some(t) = triple.match_at(&joined, 0) else { return none };
    let tg = |n: &str| named(&triple, &joined, &t, n).unwrap().to_vec();
    if tg("name") != name {
        return none;
    }
    let all_left: Vec<Text> = rows.iter().map(|r| r.1.clone()).collect();
    let all_right: Vec<Text> = rows.iter().map(|r| r.2.clone()).collect();
    let nl = normalized_integer_lines(&all_left)?;
    let nr = normalized_integer_lines(&all_right)?;
    let want = cs(&format!("addiu $a1, $zero, {}", st(&tg("value"))));
    if !nl.iter().zip(nr.iter()).any(|(l, r)| l.is_empty() && *r == want) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let end = match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return none,
    };
    let body_shape = shape(
        "s32 @valuevar; if ((@gate == @mode) && (@valuevar = @value, (M2C_FIELD(M2C_FIELD(&@owner, void **, @stateoff), u16 *, @status) == @gate))) { M2C_FIELD(&@dest, s16 *, @outone) = @value; M2C_FIELD(&@dest, s16 *, @outtwo) = @value; } else { M2C_FIELD(&@dest, s16 *, @outone) = (s16) M2C_FIELD(@arg, s32 *, @one); M2C_FIELD(&@dest, s16 *, @outtwo) = (s16) M2C_FIELD(@arg, s32 *, @two); @valuevar = M2C_FIELD(@arg, s32 *, @three); } M2C_FIELD(&@dest, s16 *, @outthree) = (s16) @valuevar;",
        &["mode", "value", "stateoff", "status", "outone", "outtwo", "outthree", "one", "two", "three"],
    );
    let body = collapse(slice(&part.clean, part.opening + 1, end - 1));
    let draft = body_shape.match_at(&body, 0);
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bvoid\s+{}\(void \*({IDENT})\)\s*$", st(&escape(name))));
    let sig = sig_re.search(head, 0);
    let (Some(d), Some(sig)) = (draft, sig) else { return none };
    let bg = |n: &str| named(&body_shape, &body, &d, n).unwrap().to_vec();
    if head[sig[2].unwrap()..sig[3].unwrap()] != bg("arg")[..] || bg("gate") != tg("gate") {
        return none;
    }
    for key in ["mode", "status", "value", "one", "two", "three"] {
        if integer(&bg(key))? != integer(&tg(key))? {
            return none;
        }
    }
    let (Some(owner), Some(dest)) = (resolve(&bg("owner")), resolve(&bg("dest"))) else { return none };
    if Some(owner.checked_add(integer(&bg("stateoff"))?)?) != resolve(&tg("state")) {
        return none;
    }
    for field in ["one", "two", "three"] {
        if Some(dest.checked_add(integer(&bg(&format!("out{field}")))?)?) != resolve(&tg(&format!("dest{field}"))) {
            return none;
        }
    }
    let (var, gate) = (st(&bg("valuevar")), st(&bg("gate")));
    let status = format!("M2C_FIELD(M2C_FIELD(&{}, void **, {}), u16 *, {})", st(&bg("owner")), st(&bg("stateoff")), st(&bg("status")));
    let out = |f: &str| format!("M2C_FIELD(&{}, s16 *, {})", st(&bg("dest")), st(&bg(&format!("out{f}"))));
    let (left, right, tail) = (out("one"), out("two"), out("three"));
    let inp = |f: &str| format!("M2C_FIELD({}, s32 *, {})", st(&bg("arg")), st(&bg(f)));
    let (i0, i1, i2) = (inp("one"), inp("two"), inp("three"));
    let (mode, value) = (st(&bg("mode")), st(&bg("value")));
    let fixed = format!(
        "\n    s32 {var};\n\n    if (({gate} == {mode}) && (({var} = {status}) == {gate})) {{\n        {var} = {value};\n        {left} = {var};\n        {right} = {var};\n    }} else {{\n        {left} = (s16) {i0};\n        {right} = (s16) {i1};\n        {var} = {i2};\n    }}\n    {tail} = (s16) {var};\n"
    );
    Some(vec![("measured_shared_halfword_literal".to_string(), edit(&part.source, &[(part.opening + 1, end - 1, cs(&fixed))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_halfword_stores.variants" => {
            if a.len() != 4 || a[..3].iter().any(|x| *x == "none") || !a[2].starts_with('[') {
                return Some("ni".into());
            }
            let mut rows: Vec<Row> = vec![];
            for r in items(a[2]) {
                let p = items(r);
                if p.len() != 3 {
                    return Some("ni".into());
                }
                rows.push((text(p[0]), text(p[1]), text(p[2])));
            }
            let table: Option<Vec<(Text, i128)>> = (a[3] != "none").then(|| {
                items(a[3])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
