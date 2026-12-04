//! measured_flag_count_loop.py: recover a counted record walk whose bound is a separately named global.
//! Public: [`variants`]`(source, name, header, rows, resolve)`; `rows` are `(tag, target, candidate)`, `resolve` Python's symbol ->
//! address callable (`None`: not given). `None` (answered `ni`) only where the Python raises or reads what this port does not
//! (a number `integer` rejects or beyond an `i128`).
use super::csource::{blank, rfind_char, strip, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const FAMILY: &str = "measured_flag_count_loop";

const BODY: &str = "
    s32 @hits; s32 @index; void *@cursor;
    @index = 0;
    @cursor = M2C_FIELD(&@owner, void **, @owneroff);
    @hits = 0;
    if (M2C_FIELD(&@state, s32 *, @countoff) > 0) {
        do {
            if (M2C_FIELD(@cursor, s32 *, @activeoff) != 0) {
                if (M2C_FIELD(@cursor, u16 *, @flagoff) != 0) {
                    if (!(@arg & @maskone)) { @index += 1; }
                    else { goto @hitlabel; }
                } else {
                    if (@arg & @masktwo) { @hitlabel: @hits += 1; }
                    goto @nextlabel;
                }
            } else { @nextlabel: @index += 1; }
            @cursor += @stride;
        } while (@index < M2C_FIELD(&@state, s32 *, @countoff));
    }
    return @hits;
";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
/// `t[a:b]` for non-negative bounds.
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    if a >= b || a >= t.len() {
        &[]
    } else {
        &t[a..b.min(t.len())]
    }
}
/// Each `typedef <expected> <typ>;` appears exactly once in `context` with that spelling.
fn typedefs_ok(context: &[char], list: &[(&str, &str)]) -> bool {
    for (typ, expected) in list {
        let aliases = finditer(&re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")), context, 0, context.len());
        if aliases.len() != 1 {
            return false;
        }
        let a = strip(group(context, &aliases[0], 1)).to_vec();
        if fullmatch(&[&cs(expected)], 0, &a).is_none() {
            return false;
        }
    }
    true
}
/// The module's `M2C_FIELD` macro is defined exactly once, with the byte-offset body.
fn field_macro_ok(context: &[char]) -> bool {
    let mac = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)"), context, 0, context.len());
    mac.len() == 1 && sub(&re(r"\s+"), group(context, &mac[0], 1), &[]) == cs("(*(type_ptr)((s8*)(expr)+(offset)))")
}
fn macro_names(context: &[char]) -> BTreeSet<Text> {
    finditer(&re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")), context, 0, context.len())
        .iter()
        .map(|x| group(context, x, 1).to_vec())
        .collect()
}

/// `variants(source, name, header, rows, resolve)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let mut lefts: Vec<Text> = vec![];
    for (_, left, _) in rows {
        if !left.is_empty() {
            lefts.push(left.clone());
        }
    }
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let cre = re(&format!(r"lui \$v0, %hi\((?P<count>{IDENT})\)\nlw \$v0, %lo\((?P=count)\)\(\$v0\)"));
    let Some(found) = cre.search(&target, 0) else { return none };
    if re(r"blez \$v0, \d+").search(&target, 0).is_none() {
        return none;
    }
    let countname = group(&target, &found, cre.names["count"]).to_vec();
    let Some(part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&x| x != 0) else { return none };
    if re(r"/\*|//|(?m:^\s*#)").search(sl(source, part.opening + 1, end.saturating_sub(1)), 0).is_some() {
        return none;
    }
    let sh = shape(BODY, &["owneroff", "countoff", "activeoff", "flagoff", "maskone", "masktwo", "stride"]);
    let w = words(sl(&part.clean, part.opening + 1, end.saturating_sub(1)));
    let Some(m) = sh.match_at(&w, 0) else { return none };
    let g = |k: &str| -> Text { group(&w, &m, sh.names[k]).to_vec() };
    let sig = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+{}\s*\)\s*$", e(name), e(&g("arg"))));
    let head = &part.clean[..part.opening];
    let Some(sg) = sig.search(head, 0) else { return none };
    if head[sg[0].unwrap()..].contains(&'\n') {
        return none;
    }
    let names: Vec<Text> = ["hits", "index", "cursor", "owner", "state", "arg", "hitlabel", "nextlabel"].iter().map(|k| g(k)).collect();
    let uniq: BTreeSet<&Text> = names.iter().collect();
    if uniq.len() != names.len() || names.contains(&countname) {
        return none;
    }
    let (base, count) = (resolve(&g("state")), resolve(&countname));
    let (Some(base), Some(count)) = (base, count) else { return none };
    if count != base + integer(&g("countoff"))? {
        return none;
    }
    // Python's chained comparisons are lazy: a later number is read only when the earlier ones pass.
    let ok = {
        let mut ok = false;
        'chk: {
            let a = integer(&g("activeoff"))?;
            if !(0..=32767).contains(&a) {
                break 'chk;
            }
            let f = integer(&g("flagoff"))?;
            if !(0..=32767).contains(&f) {
                break 'chk;
            }
            let st_ = integer(&g("stride"))?;
            if !(0 < st_ && st_ <= 32767) {
                break 'chk;
            }
            let m1 = integer(&g("maskone"))?;
            if !(0 < m1 && m1 <= 65535) {
                break 'chk;
            }
            let m2 = integer(&g("masktwo"))?;
            ok = 0 < m2 && m2 <= 65535;
        }
        ok
    };
    if !ok {
        return none;
    }
    let (flagoff, stride) = (integer(&g("flagoff"))?, integer(&g("stride"))?);
    if !(contains(&target, &format!("lhu $v0, {flagoff}($v1)")) && contains(&target, &format!("addiu $v1, $v1, {stride}"))) {
        return none;
    }
    let mut ctx_in = header.to_vec();
    ctx_in.push('\n');
    ctx_in.extend_from_slice(source);
    let context = blank(&ctx_in);
    let macros = macro_names(&context);
    let mut banned: Vec<Text> = names.clone();
    banned.push(countname.clone());
    banned.push(cs("__repair_zero"));
    if banned.iter().any(|b| macros.contains(b)) {
        return none;
    }
    if re(&format!(r"\b{}\b|\b__repair_zero\b", e(&countname))).search(&context, 0).is_some() {
        return none;
    }
    if !typedefs_ok(&context, &[("s32", r"(?:signed\s+)?int"), ("s8", r"(?:signed\s+)?char"), ("u16", r"unsigned\s+short(?:\s+int)?")]) {
        return none;
    }
    if !field_macro_ok(&context) {
        return none;
    }
    let s = |k: &str| st(&g(k));
    let (h, i, p, arg, hit, next_) = (s("hits"), s("index"), s("cursor"), s("arg"), s("hitlabel"), s("nextlabel"));
    let cn = st(&countname);
    let body = format!(
        "
    int __repair_zero;
    s32 {h};
    s32 {i};
    void *{p};
    {i} = 0;
    {p} = M2C_FIELD(&{}, void **, {});
    {h} = 0;
    __repair_zero = 0;
    if ({cn} > __repair_zero) {{
        do {{
            if (M2C_FIELD({p}, s32 *, {}) != 0) {{
                if (M2C_FIELD({p}, u16 *, {}) != 0) {{
                    if ({arg} & {}) goto {hit};
                }} else if ({arg} & {}) goto {hit};
            }}
            goto {next_};
{hit}:
            {h} += 1;
{next_}:
            {i} += 1;
            {p} += {};
        }} while ({i} < {cn});
    }}
    return {h};
",
        s("owner"), s("owneroff"), s("activeoff"), s("flagoff"), s("maskone"), s("masktwo"), s("stride"),
    );
    let ls = (rfind_char(&part.clean, '\n', part.opening) + 1) as usize;
    let _ = span;
    Some(vec![(
        FAMILY.to_string(),
        edit(source, &[(part.opening + 1, end - 1, cs(&body)), (ls, ls, cs(&format!("extern s32 {cn};\n")))]),
    )])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_flag_count_loop.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|p| { let q = items(p); (text(q[0]), q[1].parse::<i128>().unwrap()) }).collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
