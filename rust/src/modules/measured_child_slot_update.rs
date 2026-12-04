//! measured_child_slot_update.py: reuse a child parameter and stage the measured indexed slot addresses.
//! Public: [`variants`]`(source, name, header, rows, flags, resolve)`; `rows` are `(tag, left, right)`; `flags` the compiler flags
//! (`none` and the empty list are the same set); `resolve` is Python's callable symbol -> address (`None`: not given; an empty
//! table is read as not given, as Python reads an empty dict). `None` (`ni`) only where the Python raises (`integer` of a number
//! it rejects, `normalized_integer_lines` on a non-ASCII hex digit).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, slice};
use super::wave31a_util::count_sub;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const FAMILY: &str = "measured_child_slot_update";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const BODY: &str = "
    u16 @flag; u8 @index; void *@child;
    if (M2C_FIELD(M2C_FIELD(&@state, void **, @stateoff), u16 *, @gateoff) == 0) {
        @flag = M2C_FIELD(M2C_FIELD(&@state, void **, @stateoff), u16 *, @flagoff);
        if (@flag == 1) {
            @index = M2C_FIELD(M2C_FIELD(@arg, s32 **, @indexbase), u8 *, @indexoff);
            if ((@index < @limit) && (M2C_FIELD((@table + (@index * @stride)), u16 *, @maskoff) & @mask)) {
                @child = M2C_FIELD(@arg, void **, @childoff);
                @callee(@child, @callvalue);
                M2C_FIELD(M2C_FIELD(@child, void **, @firstoff), s32 *, @valueoff) = (s32) @flag;
                M2C_FIELD(M2C_FIELD(@child, void **, @secondoff), s32 *, @valueoff) = (s32) @flag;
                M2C_FIELD((@table + (*M2C_FIELD(@arg, s32 **, @indexbase) * @stride)), s16 *, @zerooff) = 0;
                M2C_FIELD((@table + (*M2C_FIELD(@arg, s32 **, @indexbase) * @stride)), s16 *, @lastoff) = @last;
            }
        }
    }
";
const NUMBERS: [&str; 17] = [
    "stateoff", "gateoff", "flagoff", "indexbase", "indexoff", "limit", "stride", "maskoff", "mask", "childoff", "callvalue", "firstoff", "secondoff",
    "valueoff", "zerooff", "lastoff", "last",
];

/// `variants(source, name, header, rows, flags, resolve)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], flags: &[Text], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let has_flag = |set: &[&str]| flags.iter().any(|f| set.iter().any(|s| *f == cs(s)));
    let Some(resolve) = resolve else { return none };
    if !has_flag(&["-mgp32", "-mabi=32"]) || has_flag(&["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"]) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    let raw = slice(source, part.opening + 1, end - 1);
    if re(r"/\*|//").search(raw, 0).is_some() || re_m(r"^\s*#").search(raw, 0).is_some() {
        return none;
    }
    let sh = shape(BODY, &NUMBERS);
    let body = collapse(slice(&part.clean, part.opening + 1, end - 1));
    let Some(mt) = sh.match_at(&body, 0) else { return none };
    let m = |k: &str| group(&body, &mt, sh.names[k]).to_vec();
    let ms = |k: &str| st(&m(k));
    let sig = re(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\*\s*{}\s*\)\s*$", e(name), e(&m("arg")))).search(slice(&part.clean, 0, part.opening), 0);
    if sig.is_none() {
        return none;
    }
    let role_keys = ["flag", "index", "child", "state", "arg", "table", "callee"];
    let roles: Vec<Text> = role_keys.iter().map(|k| m(k)).collect();
    if (0..roles.len()).any(|i| roles[..i].contains(&roles[i])) || integer(&m("stride"))? != 68 {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let origin_re = re(&format!(r"lui \$v1, %hi\((?P<name>{IDENT})\)\nlw \$v1, %lo\((?P=name)\)\(\$v1\)"));
    let origin = origin_re.search(&target, 0);
    let Some(origin) = origin else { return none };
    let Some(base) = resolve(&m("state")) else { return none };
    if resolve(group(&target, &origin, 1)) != Some(base + integer(&m("stateoff"))?) {
        return none;
    }
    let okeys = ["gateoff", "flagoff", "indexbase", "indexoff", "maskoff", "childoff", "firstoff", "secondoff", "valueoff", "zerooff", "lastoff"];
    let mut off: std::collections::HashMap<&str, i128> = Default::default();
    for k in okeys {
        off.insert(k, integer(&m(k))?);
    }
    if off.values().any(|n| !(0..=32767).contains(n)) {
        return none;
    }
    let table = ms("table");
    let in_target = |s: &str| count_sub(&target, &cs(s)) > 0;
    let (limit, mask) = (integer(&m("limit"))?, integer(&m("mask"))?);
    let checks = [
        in_target(&format!("lhu $v0, {}($v1)", off["gateoff"])),
        in_target(&format!("lhu $s2, {}($v1)", off["flagoff"])),
        in_target(&format!("lbu $a0, {}($v0)", off["indexoff"])),
        in_target(&format!("sltiu $v0, $a0, {limit}")),
        in_target(&format!("andi $v0, $v0, {mask}")),
        in_target(&format!("lhu $v0, {}($v0)", off["maskoff"])),
        in_target(&format!("lui $v0, %hi({table})\nlw $v0, %lo({table})($v0)")),
        in_target(&format!("lui $a0, %hi({table})\nlw $a0, %lo({table})($a0)")),
        in_target(&format!("sh $zero, {}($v0)", off["zerooff"])),
    ];
    if !checks.iter().all(|c| *c) {
        return none;
    }
    let call = re(&format!(
        r"move \$s0, \$s1\nlw \$s1, {}\(\$s1\)\naddiu \$a1, \$zero, {}\njal {}\nmove \$a0, \$s1",
        off["childoff"],
        integer(&m("callvalue"))?,
        e(&m("callee"))
    ));
    if call.search(&target, 0).is_none() {
        return none;
    }
    for key in ["firstoff", "secondoff"] {
        if !in_target(&format!("lw $v0, {}($s1)\nsw $s2, {}($v0)", off[key], off["valueoff"])) {
            return none;
        }
    }
    let last = integer(&m("last"))?;
    if re(&format!(
        r"sll \$v0, \$v1, 4\naddu \$v0, \$v0, \$v1\nsll \$v0, \$v0, 2\naddu \$a0, \$a0, \$v0\naddiu \$v0, \$zero, {last}\nsh \$v0, {}\(\$a0\)",
        off["lastoff"]
    ))
    .search(&target, 0)
    .is_none()
    {
        return none;
    }
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let context = blank(&all);
    let fresh = ["__repair_original", "__repair_base", "__repair_slot", "__repair_addr"];
    let types = ["s8", "u8", "s16", "u16", "s32", "M2C_UNK"];
    let macro_re = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})"));
    let macros: Vec<Text> = macro_re.find_all(&context).iter().map(|h| group(&context, h, 1).to_vec()).collect();
    let mut watched: Vec<Text> = roles.clone();
    watched.extend(fresh.iter().map(|s| cs(s)));
    watched.extend(types.iter().map(|s| cs(s)));
    if macros.iter().any(|x| watched.contains(x))
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
        || fresh.iter().any(|n| re(&format!(r"\b{n}\b")).search(&context, 0).is_some())
    {
        return none;
    }
    for (typ, expected) in [
        ("s8", r"(?:signed\s+)?char"),
        ("u8", r"unsigned\s+char"),
        ("s16", r"(?:signed\s+)?short(?:\s+int)?"),
        ("u16", r"unsigned\s+short(?:\s+int)?"),
        ("s32", r"(?:signed\s+)?int"),
        ("M2C_UNK", r"s32"),
    ] {
        let hits = re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")).find_all(&context);
        if hits.len() != 1 || re(&format!(r"(?:{expected})\Z")).match_at(strip(group(&context, &hits[0], 1)), 0).is_none() {
            return none;
        }
    }
    let hits = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)").find_all(&context);
    let squeezed: Text = if hits.len() == 1 { group(&context, &hits[0], 1).iter().copied().filter(|c| !py_isspace(*c)).collect() } else { vec![] };
    if hits.len() != 1 || squeezed != cs("(*(type_ptr)((s8*)(expr)+(offset)))") {
        return none;
    }
    if re(&format!(r"\bextern\s+s32\s+{}\s*;", e(&m("table")))).search(&context, 0).is_none() {
        return none;
    }
    let (a, flag, index, child, callee, state) = (ms("arg"), ms("flag"), ms("index"), ms("child"), ms("callee"), ms("state"));
    let addr = format!("(*M2C_FIELD(__repair_original, s32 **, {}) * {})", ms("indexbase"), ms("stride"));
    let (stateoff, gateoff, flagoff, indexbase, indexoff) = (ms("stateoff"), ms("gateoff"), ms("flagoff"), ms("indexbase"), ms("indexoff"));
    let (limit_s, stride, maskoff, mask_s, childoff, callvalue) = (ms("limit"), ms("stride"), ms("maskoff"), ms("mask"), ms("childoff"), ms("callvalue"));
    let (firstoff, valueoff, secondoff, zerooff, lastoff, last_s) = (ms("firstoff"), ms("valueoff"), ms("secondoff"), ms("zerooff"), ms("lastoff"), ms("last"));
    let replacement = format!(
        "
    s32 __repair_base;
    s32 __repair_slot;
    s32 __repair_addr;
    u16 {flag};
    u8 {index};
    void *{child};
    void *__repair_original;
    if (M2C_FIELD(M2C_FIELD(&{state}, void **, {stateoff}), u16 *, {gateoff}) == 0) {{
        {flag} = M2C_FIELD(M2C_FIELD(&{state}, void **, {stateoff}), u16 *, {flagoff});
        if ({flag} == 1) {{
            {index} = M2C_FIELD(M2C_FIELD({a}, s32 **, {indexbase}), u8 *, {indexoff});
            if (({index} < {limit_s}) && ((__repair_base = {table}, __repair_base += {index} * {stride}, M2C_FIELD(__repair_base, u16 *, {maskoff})) & {mask_s})) {{
                __repair_original = {a};
                {a} = M2C_FIELD({a}, void **, {childoff});
                {callee}({a}, {callvalue});
                M2C_FIELD(M2C_FIELD({a}, void **, {firstoff}), s32 *, {valueoff}) = (s32) {flag};
                M2C_FIELD(M2C_FIELD({a}, void **, {secondoff}), s32 *, {valueoff}) = (s32) {flag};
                __repair_slot = {table};
                __repair_addr = __repair_slot + {addr};
                M2C_FIELD(__repair_addr, s16 *, {zerooff}) = 0;
                __repair_slot += {addr};
                M2C_FIELD(__repair_slot, s16 *, {lastoff}) = {last_s};
            }}
        }}
    }}
"
    );
    Some(vec![(FAMILY.to_string(), edit(source, &[(part.opening + 1, end - 1, cs(&replacement))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_child_slot_update.variants" => {
            if a.len() != 6 || [0, 1, 2, 3].iter().any(|&i| a[i] == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let flags: Vec<Text> = if a[4] == "none" { vec![] } else { items(a[4]).iter().map(|f| text(f)).collect() };
            let table: Option<Vec<(Text, i128)>> = (a[5] != "none" && a[5] != "[]").then(|| {
                items(a[5])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &flags, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
