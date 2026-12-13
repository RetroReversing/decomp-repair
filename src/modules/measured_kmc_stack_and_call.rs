//! measured_kmc_stack_and_call.py: recover a contiguous stack array and measured call-argument scheduling.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address (`None`: not given). `None` (`ni`) only where the Python raises (`integer` of a number it rejects,
//! `normalized_integer_lines` on a non-ASCII hex digit) or reads digits this port does not (non-ASCII, beyond an `i128`).
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn digits(t: &[char]) -> Option<i128> {
    if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    st(t).parse().ok()
}

const STACK_SOURCE: &str = "
    s32 @first; s32 @second; s32 @third; s32 @offset; u32 @index;
    @index = 0; @offset = 0x10; @first = 0; @second = 0; @third = 0;
    do { @index += 1; @call(@arg, M2C_FIELD(@arg, s32 *, @field) + @offset, &@first); @offset += 0x14; }
    while (@index < 0xCU);
";
const CALL_SOURCE: &str = "
    if (M2C_FIELD(&@owner, s32 *, @guardoff) != 0) {
        @call(M2C_FIELD(&@other, s32 *, @firstoff),
        M2C_FIELD(@arg, u8 *, @second), M2C_FIELD(@arg, u8 *, @third),
        M2C_FIELD(@arg, u8 *, @fourth), (s32) M2C_FIELD(@arg, u8 *, @fifth));
    }
";

fn stack_target() -> String {
    format!(
        r"addiu \$sp, \$sp, -48\nsw \$s2, 40\(\$sp\)\nmove \$s2, \$a0\nsw \$s1, 36\(\$sp\)\nmove \$s1, \$zero\nsw \$s0, 32\(\$sp\)\naddiu \$s0, \$zero, 16\nsw \$ra, 44\(\$sp\)\nsw \$zero, 16\(\$sp\)\nsw \$zero, 20\(\$sp\)\nsw \$zero, 24\(\$sp\)\nlw \$a1, (?P<field>\d+)\(\$s2\)\naddiu \$s1, \$s1, 1\nmove \$a0, \$s2\naddiu \$a2, \$sp, 16\njal (?P<call>{IDENT})\naddu \$a1, \$a1, \$s0\nsltiu \$v0, \$s1, 12\nbnez \$v0, 44\naddiu \$s0, \$s0, 20\nlw \$ra, 44\(\$sp\)\nlw \$s2, 40\(\$sp\)\nlw \$s1, 36\(\$sp\)\nlw \$s0, 32\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 48\Z"
    )
}
fn call_target() -> String {
    format!(
        r"lui \$v0, %hi\((?P<guard>{IDENT})\)\nlw \$v0, %lo\((?P=guard)\)\(\$v0\)\naddiu \$sp, \$sp, -32\nmove \$v1, \$a0\nbeqz \$v0, 56\nsw \$ra, 24\(\$sp\)\nlbu \$v0, (?P<fifth>\d+)\(\$v1\)\nlui \$a0, %hi\((?P<first>{IDENT})\)\nlw \$a0, %lo\((?P=first)\)\(\$a0\)\nlbu \$a1, (?P<second>\d+)\(\$v1\)\nlbu \$a2, (?P<third>\d+)\(\$v1\)\nlbu \$a3, (?P<fourth>\d+)\(\$v1\)\njal (?P<call>{IDENT})\nsw \$v0, 16\(\$sp\)\nlw \$ra, 24\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 32\Z"
    )
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if rows.len() != 19 && rows.len() != 26 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let has = |a: &str, b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    let body = collapse(part.body());
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend(blank(header));
    let sig_re = |args: &str| re(&format!(r"\bvoid {}\(void \*{}\)\s*$", e(name), args)).search(slice(&part.clean, 0, part.opening), 0);

    let stack_re = re(&stack_target());
    if let Some(hit) = stack_re.match_at(&target, 0) {
        let sh = shape(STACK_SOURCE, &["field"]);
        let Some(draft) = sh.match_at(&body, 0) else { return none };
        if !has("sw $zero, 16($sp)", "") {
            return none;
        }
        let d = |k: &str| group(&body, &draft, sh.names[k]).to_vec();
        let t = |k: &str| group(&target, &hit, stack_re.names[k]).to_vec();
        let array = "__repair_words";
        let names = [d("first"), d("second"), d("third")];
        let want = ["sp10", "sp14", "sp18"];
        if !names.iter().zip(want).all(|(n, w)| *n == cs(w)) || d("call") != t("call") {
            return none;
        }
        if integer(&d("field"))? != digits(&t("field"))? || re(array).search(&context, 0).is_some() || sig_re(&st(&d("arg"))).is_none() {
            return none;
        }
        let body_src = slice(source, part.opening + 1, part.end - 1);
        let decl = re(r"\bs32 sp10;\s*s32 sp14;\s*s32 sp18;");
        let found = decl.find_all(body_src);
        if found.len() != 1 {
            return none;
        }
        let mut text = sub(&decl, body_src, &cs(&format!("s32 {array}[3];")));
        for (i, old) in want.iter().enumerate() {
            text = sub(&re(&format!(r"(?&){}\b", old)), &text, &cs(array));
            text = sub(&re(&format!(r"\b{}\b", old)), &text, &cs(&format!("{array}[{i}]")));
        }
        return Some(vec![("measured_three_word_stack_array".to_string(), edit(source, &[(part.opening + 1, part.end - 1, text)]))]);
    }
    let Some(resolve) = resolve else { return none };
    let call_re = re(&call_target());
    let Some(hit) = call_re.match_at(&target, 0) else { return none };
    let sh = shape(CALL_SOURCE, &["guardoff", "firstoff", "second", "third", "fourth", "fifth"]);
    let Some(draft) = sh.match_at(&body, 0) else { return none };
    if !has("move $v1, $a0", "") {
        return none;
    }
    let d = |k: &str| group(&body, &draft, sh.names[k]).to_vec();
    let t = |k: &str| group(&target, &hit, call_re.names[k]).to_vec();
    if d("call") != t("call") || sig_re(&st(&d("arg"))).is_none() {
        return none;
    }
    for key in ["second", "third", "fourth", "fifth"] {
        if integer(&d(key))? != digits(&t(key))? {
            return none;
        }
    }
    for (base, offset, symbol) in [("owner", "guardoff", "guard"), ("other", "firstoff", "first")] {
        let Some(value) = resolve(&d(base)) else { return none };
        if Some(value + integer(&d(offset))?) != resolve(&t(symbol)) {
            return none;
        }
    }
    let (obj, first) = ("__repair_call_base", "__repair_call_first");
    if re(&format!("{obj}|{first}")).search(&context, 0).is_some() {
        return none;
    }
    let (arg, call) = (st(&d("arg")), st(&d("call")));
    let (owner, guardoff, other, firstoff) = (st(&d("owner")), st(&d("guardoff")), st(&d("other")), st(&d("firstoff")));
    let (second, third, fourth, fifth) = (st(&d("second")), st(&d("third")), st(&d("fourth")), st(&d("fifth")));
    let fixed = format!(
        "\n    void *{obj};\n    s32 {first};\n    {obj} = {arg};\n    if (M2C_FIELD(&{owner}, s32 *, {guardoff}) != 0) {{\n        {first} = M2C_FIELD(&{other}, s32 *, {firstoff});\n        {call}({first}, M2C_FIELD({obj}, u8 *, {second}),\n             M2C_FIELD({obj}, u8 *, {third}), M2C_FIELD({obj}, u8 *, {fourth}),\n             (s32) M2C_FIELD({obj}, u8 *, {fifth}));\n    }}\n"
    );
    Some(vec![("measured_staged_guarded_color_call".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&fixed))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_stack_and_call.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none" && a[4] != "[]").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
