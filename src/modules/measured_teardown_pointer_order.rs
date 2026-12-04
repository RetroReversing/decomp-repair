//! measured_teardown_pointer_order.py: recover the two global pointer lifetimes of a measured teardown sequence.
//! Public: [`variants`]`(source, name, header, rows, flags, resolve)`; `rows` are `(tag, target, candidate)`, `flags` the compiler
//! flags (`None`: none given), `resolve` Python's symbol -> address callable (`None`: not given). `None` (answered `ni`) only where the
//! Python raises or reads what this port does not (a number `integer` rejects or beyond an `i128`).
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const FAMILY: &str = "measured_teardown_pointer_order";

const BODY: &str = "
    @first();
    @reset(@argone, @argtwo);
    @phase = @phasevalue;
    M2C_FIELD(@selection, M2C_UNK **, @callbackoffa) = &@callbacka;
    M2C_FIELD(@selection, M2C_UNK **, @callbackoffb) = &@callbackb;
    M2C_FIELD(M2C_FIELD(&@state, void **, @stateoff), s16 *, @flagoff) = 0;
    @teardown(M2C_FIELD(&@state, void **, @stateoff));
    @finish();
    return 1;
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

/// `variants(source, name, header, rows, flags, resolve)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], flags: Option<&[Text]>, resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let flags: Vec<String> = flags.unwrap_or(&[]).iter().map(|f| st(f)).collect();
    let has = |n: &str| flags.iter().any(|f| f == n);
    let Some(resolve) = resolve else { return none };
    if !(has("-mgp32") || has("-mabi=32")) || ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"].iter().any(|f| has(f)) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&x| x != 0) else { return none };
    if re(r"/\*|//|(?m:^\s*#)").search(sl(source, part.opening + 1, end.saturating_sub(1)), 0).is_some() {
        return none;
    }
    let sh = shape(BODY, &["phasevalue", "callbackoffa", "callbackoffb", "stateoff", "flagoff"]);
    let w = words(sl(&part.clean, part.opening + 1, end.saturating_sub(1)));
    let Some(m) = sh.match_at(&w, 0) else { return none };
    let g = |k: &str| -> Text { group(&w, &m, sh.names[k]).to_vec() };
    let sig = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+{}\s*,\s*M2C_UNK\s+{}\s*\)\s*$", e(name), e(&g("argone")), e(&g("argtwo"))));
    if sig.search(&part.clean[..part.opening], 0).is_none() {
        return none;
    }
    let roles: Vec<Text> =
        ["first", "reset", "argone", "argtwo", "phase", "selection", "callbacka", "callbackb", "state", "teardown", "finish"].iter().map(|k| g(k)).collect();
    let uniq: BTreeSet<&Text> = roles.iter().collect();
    if uniq.len() != roles.len() {
        return none;
    }
    let mut sides: Vec<Text> = vec![];
    for side in 0..2 {
        let picked: Vec<Text> = rows.iter().map(|r| if side == 0 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
        sides.push(normalized_integer_lines(&picked)?.join(&'\n'));
    }
    let (target, candidate) = (&sides[0], &sides[1]);
    let select = e(&g("selection"));
    let order = re(&format!(
        r"lui \$v1, %hi\({select}\)\nlw \$v1, %lo\({select}\)\(\$v1\)\nlui \$a0, %hi\((?P<list>{IDENT})\)\nlw \$a0, %lo\((?P=list)\)\(\$a0\)"
    ));
    let Some(found) = order.search(target, 0) else { return none };
    if order.search(candidate, 0).is_some() {
        return none;
    }
    let list_name = group(target, &found, order.names["list"]).to_vec();
    let (base, actual) = (resolve(&g("state")), resolve(&list_name));
    let Some(base) = base else { return none };
    if actual != Some(base + integer(&g("stateoff"))?) {
        return none;
    }
    let (a, b, field) = (integer(&g("callbackoffa"))?, integer(&g("callbackoffb"))?, integer(&g("flagoff"))?);
    if ![a, b, field].iter().all(|o| (0..=32767).contains(o)) || (a - b).abs() < 4 {
        return none;
    }
    let s = |k: &str| st(&g(k));
    let phasevalue = integer(&g("phasevalue"))?;
    let checks = [
        format!("jal {}", s("first")),
        format!("jal {}", s("reset")),
        format!("addiu $v0, $zero, {phasevalue}\nlui $at, %hi({})\nsb $v0, %lo({})($at)", s("phase"), s("phase")),
        format!("lui $v0, %hi({})\naddiu $v0, $v0, %lo({})\nsw $v0, {a}($v1)", s("callbacka"), s("callbacka")),
        format!("lui $v0, %hi({})\naddiu $v0, $v0, %lo({})\nsw $v0, {b}($v1)", s("callbackb"), s("callbackb")),
        format!("jal {}\nsh $zero, {field}($a0)", s("teardown")),
        format!("jal {}\nnop", s("finish")),
    ];
    if !checks.iter().all(|c| contains(target, c)) {
        return none;
    }
    let mut ctx_in = header.to_vec();
    ctx_in.push('\n');
    ctx_in.extend_from_slice(source);
    let context = blank(&ctx_in);
    let macros = macro_names(&context);
    let mut banned: Vec<Text> = roles.clone();
    for t in ["__repair_list", "__repair_selection", "s8", "s16", "s32", "M2C_UNK"] {
        banned.push(cs(t));
    }
    if banned.iter().any(|x| macros.contains(x))
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
        || ["__repair_list", "__repair_selection"].iter().any(|n| re(&format!(r"\b{n}\b")).search(&context, 0).is_some())
    {
        return none;
    }
    if !typedefs_ok(&context, &[("s8", r"(?:signed\s+)?char"), ("s16", r"(?:signed\s+)?short(?:\s+int)?"), ("s32", r"(?:signed\s+)?int"), ("M2C_UNK", "s32")]) {
        return none;
    }
    if !field_macro_ok(&context) {
        return none;
    }
    for (typ, role) in [(r"void\s*\*", "selection"), (r"s8\s+", "phase"), (r"M2C_UNK\s+", "state")] {
        if re(&format!(r"\bextern\s+{typ}\s*{}\s*;", e(&g(role)))).search(&context, 0).is_none() {
            return none;
        }
    }
    let (gname, state) = (s("selection"), s("state"));
    let base_expr = format!("M2C_FIELD(&{state}, void **, {})", s("stateoff"));
    let body = format!(
        "    {}({}, {});
    {} = {};
    __repair_list = (s16 *)((char *){base_expr} + {});
    __repair_selection = {gname};
    M2C_FIELD(__repair_selection, M2C_UNK **, {}) = &{};
    M2C_FIELD(__repair_selection, M2C_UNK **, {}) = &{};
    *__repair_list = 0;
    {}({base_expr});
    {}();
    return 1;
",
        s("reset"), s("argone"), s("argtwo"), s("phase"), s("phasevalue"), s("flagoff"), s("callbackoffa"), s("callbacka"), s("callbackoffb"), s("callbackb"),
        s("teardown"), s("finish"),
    );
    let replacement = format!(
        "\n    s16 *__repair_list;\n    void *__repair_selection;\n    {}();\n    if ({gname}) {{\n{body}    }} else {{\n{body}    }}\n",
        s("first")
    );
    Some(vec![(FAMILY.to_string(), edit(source, &[(part.opening + 1, end - 1, cs(&replacement))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_teardown_pointer_order.variants" => {
            if a.len() != 6 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let flags: Option<Vec<Text>> = (a[4] != "none").then(|| items(a[4]).iter().map(|x| text(x)).collect());
            let table: Option<Vec<(Text, i128)>> = (a[5] != "none").then(|| {
                items(a[5]).iter().map(|p| { let q = items(p); (text(q[0]), q[1].parse::<i128>().unwrap()) }).collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, flags.as_deref(), table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
