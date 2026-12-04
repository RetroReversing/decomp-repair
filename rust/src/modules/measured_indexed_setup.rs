//! measured_indexed_setup.py: stage a signed-index table read and the two bases of a measured setup block.
//! Public: [`variants`]`(source, name, header, rows, flags, resolve)`; `rows` are `(tag, target, candidate)`, `flags` the compiler
//! flags (`None`: none given), `resolve` Python's symbol -> address callable (`None`: not given). `None` (answered `ni`) only where the
//! Python raises or reads what this port does not (a number `integer` rejects or beyond an `i128`).
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const FAMILY: &str = "measured_indexed_setup";

const BODY: &str = "
    if (M2C_FIELD(M2C_FIELD(&@state, void **, @headoff), s16 *, @kindoff) == @kind) {
        @read(M2C_FIELD((M2C_FIELD(&@state, s32 *, @tableoff) + M2C_FIELD(@global, s8 *, @indexoff)), u8 *, @byteoff));
        @call();
    }
    @reset(@firstarg, @secondarg);
    M2C_FIELD(@global, s8 *, @firstoff) = 0;
    M2C_FIELD(@global, M2C_UNK **, @pointeroneoff) = &@pointerone;
    M2C_FIELD(@global, M2C_UNK **, @pointertwooff) = &@pointertwo;
    M2C_FIELD(@global, s8 *, @lastoff) = 0;
    return 0;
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
    let sh = shape(BODY, &["headoff", "kindoff", "kind", "tableoff", "indexoff", "byteoff", "firstoff", "pointeroneoff", "pointertwooff", "lastoff"]);
    let w = words(sl(&part.clean, part.opening + 1, end.saturating_sub(1)));
    let Some(m) = sh.match_at(&w, 0) else { return none };
    let g = |k: &str| -> Text { group(&w, &m, sh.names[k]).to_vec() };
    let sig = re(&format!(
        r"\bs32\s+{}\s*\(\s*s32\s+{}\s*,\s*M2C_UNK\s+{}\s*\)\s*$",
        e(name),
        e(&g("firstarg")),
        e(&g("secondarg"))
    ));
    if sig.search(&part.clean[..part.opening], 0).is_none() {
        return none;
    }
    let roles = ["state", "global", "read", "call", "reset", "firstarg", "secondarg", "pointerone", "pointertwo"];
    let names: Vec<Text> = roles.iter().map(|k| g(k)).collect();
    let uniq: BTreeSet<&Text> = names.iter().collect();
    if uniq.len() != names.len() {
        return none;
    }
    let mut values = std::collections::BTreeMap::new();
    for k in ["kindoff", "indexoff", "byteoff", "firstoff", "pointeroneoff", "pointertwooff", "lastoff"] {
        values.insert(k, integer(&g(k))?);
    }
    if values.values().any(|v| !(0..=32767).contains(v)) {
        return none;
    }
    let mut lefts: Vec<Text> = vec![];
    for (_, left, _) in rows {
        if !left.is_empty() {
            lefts.push(left.clone());
        }
    }
    let target: Text = normalized_integer_lines(&lefts)?.join(&'\n');
    let table_re = re(&format!(
        r"lui \$v1, %hi\((?P<table>{IDENT})\)\nlw \$v1, %lo\((?P=table)\)\(\$v1\)\nlb \$v0, {}\(\$v0\)\naddu \$v1, \$v1, \$v0\njal {}\nlbu \$a0, {}\(\$v1\)",
        values["indexoff"],
        e(&g("read")),
        values["byteoff"]
    ));
    let Some(table) = table_re.search(&target, 0) else { return none };
    let tname = group(&target, &table, table_re.names["table"]).to_vec();
    let (base, tableaddr) = (resolve(&g("state")), resolve(&tname));
    let (Some(base), Some(tableaddr)) = (base, tableaddr) else { return none };
    if tableaddr != base + integer(&g("tableoff"))? {
        return none;
    }
    let glob = e(&g("global"));
    let tail = format!(
        r"lui \$a0, %hi\({glob}\)\nlw \$a0, %lo\({glob}\)\(\$a0\)\nsb \$zero, {}\(\$a0\)\nlui \$a1, %hi\({glob}\)\nlw \$a1, %lo\({glob}\)\(\$a1\).*?sw \$v1, {}\(\$a0\).*?sw \$v1, {}\(\$a0\)\nsb \$zero, {}\(\$a1\)",
        values["firstoff"], values["pointeroneoff"], values["pointertwooff"], values["lastoff"]
    );
    if rx(&[&cs(&tail)], DOTALL).search(&target, 0).is_none() {
        return none;
    }
    let mut ctx_in = header.to_vec();
    ctx_in.push('\n');
    ctx_in.extend_from_slice(source);
    let context = blank(&ctx_in);
    let macros = macro_names(&context);
    let mut banned: Vec<Text> = names.clone();
    for t in ["__repair_table", "__repair_first", "__repair_last", "s32", "s8", "s16", "u8", "M2C_UNK"] {
        banned.push(cs(t));
    }
    if banned.iter().any(|b| macros.contains(b))
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
        || ["__repair_table", "__repair_first", "__repair_last"].iter().any(|n| re(&format!(r"\b{n}\b")).search(&context, 0).is_some())
    {
        return none;
    }
    if !typedefs_ok(
        &context,
        &[("s32", r"(?:signed\s+)?int"), ("s8", r"(?:signed\s+)?char"), ("u8", r"unsigned\s+char"), ("s16", r"(?:signed\s+)?short(?:\s+int)?"), ("M2C_UNK", "s32")],
    ) {
        // Python checks the types in the order s32, s8, s16, u8, M2C_UNK; every failure answers [], so order is immaterial.
        return none;
    }
    if !field_macro_ok(&context) {
        return none;
    }
    if re(&format!(r"\bextern\s+void\s*\*\s*{glob}\s*;")).search(&context, 0).is_none() {
        return none;
    }
    let s = |k: &str| st(&g(k));
    let (state, gl) = (s("state"), s("global"));
    let body = format!(
        "
    s32 __repair_table;
    void *__repair_first;
    void *__repair_last;
    if (M2C_FIELD(M2C_FIELD(&{state}, void **, {}), s16 *, {}) == {}) {{
        __repair_table = M2C_FIELD(&{state}, s32 *, {});
        {}(M2C_FIELD((__repair_table + M2C_FIELD({gl}, s8 *, {})), u8 *, {}));
        {}();
    }}
    {}({}, {});
    __repair_first = {gl};
    M2C_FIELD(__repair_first, s8 *, {}) = 0;
    __repair_last = {gl};
    M2C_FIELD(__repair_first, M2C_UNK **, {}) = &{};
    M2C_FIELD(__repair_first, M2C_UNK **, {}) = &{};
    M2C_FIELD(__repair_last, s8 *, {}) = 0;
    return 0;
",
        s("headoff"), s("kindoff"), s("kind"), s("tableoff"), s("read"), s("indexoff"), s("byteoff"), s("call"), s("reset"), s("firstarg"),
        s("secondarg"), s("firstoff"), s("pointeroneoff"), s("pointerone"), s("pointertwooff"), s("pointertwo"), s("lastoff"),
    );
    Some(vec![(FAMILY.to_string(), edit(source, &[(part.opening + 1, end - 1, cs(&body))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_setup.variants" => {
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
