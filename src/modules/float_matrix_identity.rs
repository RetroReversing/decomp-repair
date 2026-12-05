//! float_matrix_identity.py: recover the floating diagonal and word-scaled cursors of a KMC matrix loop.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `Err(())` (answered `ni`) where the Python raises
//! (`abi_register_names`).
use super::csource::sub_with;
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{contains, group, re, re_m, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const LABEL: &str = r"\.L\w+";
const ZERO: &str = r"(?:0x0|0)?";

fn target_pattern() -> String {
    format!(
        "{}{}{}{}",
        r"move \$a2, \$zero\nlui \$at, (?:\(0x3F800000 >> 16\)|0x3F80|16256)\n".to_string() + r"mtc1 \$at, (?P<one>\$f\w+)\nmove \$a3, \$a0\n",
        format!(r"(?P<row>{LABEL}):\nmove \$v1, \$zero\nmove \$a1, \$a0\n(?P<col>{LABEL}):\n"),
        format!(r"bnel \$a2, \$v1, (?P<advance>{LABEL})\nsw \$zero, {ZERO}\(\$a1\)\nswc1 (?P=one), {ZERO}\(\$a3\)\n(?P=advance):\n"),
        r"addiu \$v1, \$v1, (?:0x1|1)\nslti \$v0, \$v1, (?:0x4|4)\nbnez \$v0, (?P=col)\naddiu \$a1, \$a1, (?:0x4|4)\naddiu \$a3, \$a3, (?:0x14|20)\naddiu \$a2, \$a2, (?:0x1|1)\nslti \$v0, \$a2, (?:0x4|4)\nbnez \$v0, (?P=row)\naddiu \$a0, \$a0, (?:0x10|16)\njr \$ra\nnop",
    )
}

const SOURCE: &str = "
    M2C_UNK32 *@base;
    M2C_UNK32 *@cursor;
    M2C_UNK32 *@diag;
    s32 @row;
    s32 @col;

    @base = @arg;
    {initialize}
    do {
        @col = 0;
        @cursor = @base;
    @inner:
        {branch}
        @col += 1;
        @cursor += 4;
        if (@col < 4) {
            goto @inner;
        }
        @diag += 0x14;
        @row += 1;
        @base += 0x10;
    } while (@row < 4);
";

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    if !contains(asm, "swc1") || !contains(asm, "bnel") {
        return Ok(false);
    }
    let mut text: Text = vec![];
    let mut first = true;
    for line in lines_of(asm).ok_or(())? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) {
            continue;
        }
        if !first {
            text.push('\n');
        }
        first = false;
        text.extend(words(&line));
    }
    let mv = re_m(r"^addu (\$\w+), (\$\w+), \$zero$");
    let text = sub_with(&mv, &text, |t, m| {
        let mut o = cs("move ");
        o.extend_from_slice(group(t, m, 1));
        o.extend(cs(", "));
        o.extend_from_slice(group(t, m, 2));
        o
    });
    let pat = format!("(?:{})\\Z", target_pattern());
    let rg = rx(&[&cs(&pat)], IGNORECASE);
    let Some(hit) = rg.match_at(&text, 0) else { return Ok(false) };
    let v = |k: &str| group(&text, &hit, rg.names[k]).to_vec();
    let (a, b, c) = (v("row"), v("col"), v("advance"));
    Ok(a != b && a != c && b != c)
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let one = "__repair_matrix_one";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !contains(source, "0x3F800000") || contains(&both, one) || !applies(asm)? {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let sig = re(&format!(r"\bvoid\s+{}\s*\(\s*M2C_UNK32\s*\*\s*({IDENT})\s*\)\s*$", escape(name).iter().collect::<String>()));
    let signature = sig.search(&part.clean[..part.opening], 0);
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start) else {
        return Err(());
    };
    let body = words(&part.clean[start..end]);
    let mut draft = None;
    'outer: for initialize in ["@row = 0; @diag = @base;", "@diag = @base; @row = 0;"] {
        for branch in [
            "if (@row != @col) { *@cursor = 0; } else { *@diag = 0x3F800000; }",
            "if (@row == @col) { *@diag = 0x3F800000; } else { *@cursor = 0; }",
        ] {
            let sh = shape(&SOURCE.replace("{initialize}", initialize).replace("{branch}", branch), &[]);
            if let Some(m) = sh.match_at(&body, 0) {
                draft = Some((sh, m));
                break 'outer;
            }
        }
    }
    let (Some(signature), Some((sh, m))) = (signature, draft) else { return Ok(None) };
    let g = |k: &str| -> Text { group(&body, &m, sh.names[k]).to_vec() };
    let argname = group(&part.clean[..part.opening], &signature, 1).to_vec();
    let mut all: Vec<Text> = sh.names.values().map(|&i| group(&body, &m, i).to_vec()).collect();
    let total = all.len();
    all.sort();
    all.dedup();
    if g("arg") != argname || all.len() != total {
        return Ok(None);
    }
    let s = |k: &str| -> String { g(k).iter().collect() };
    let (arg, cursor, diag, row, col) = (s("arg"), s("cursor"), s("diag"), s("row"), s("col"));
    let text = format!(
        "
    M2C_UNK32 *{cursor};
    M2C_UNK32 *{diag};
    s32 {row};
    s32 {col};
    f32 {one};

    {row} = 0;
    {one} = 1.0f;
    {diag} = {arg};
    do {{
        {col} = 0;
        {cursor} = {arg};
        do {{
            if ({row} == {col}) {{
                *(f32 *){diag} = {one};
            }} else {{
                *{cursor} = 0;
            }}
            {col}++;
            {cursor}++;
        }} while ({col} < 4);
        {diag} += 5;
        {row}++;
        {arg} += 4;
    }} while ({row} < 4);
"
    );
    let _ = span;
    Ok(Some(edit(source, &[(start, end, cs(&text))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_matrix_identity.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "float_matrix_identity.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(r) => opt(r, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
