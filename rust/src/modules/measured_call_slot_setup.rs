//! measured_call_slot_setup.py: recover a measured slot address and preserved incoming call argument.
//! Public: [`variants`]`(source, name, header, rows, flags, resolve)`; `rows` are `(tag, left, right)`; `flags` the compiler flags
//! (`none` and the empty list are the same set); `resolve` is Python's callable symbol -> address (`None`: not given; an empty
//! table is read as not given, as Python reads an empty dict). `None` (`ni`) only where the Python raises (`integer` of a number
//! it rejects, `normalized_integer_lines` on a non-ASCII hex digit).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const FAMILY: &str = "measured_call_slot_setup";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const HEAD: &str = "
    s32 @result;
    {stores}
    M2C_FIELD(&@global, s8 *, @flagoff) = 1;
    M2C_FIELD(@argzero, s32 *, @fieldoff) = 1;
    @result = 0;
    if (M2C_FIELD(@argone, u8 *, @testoff) != 0) {
        M2C_FIELD(&@global, void **, @owneroff) = @argzero;
        M2C_FIELD(&@global, void **, @slotoff) = @argone;
        M2C_FIELD(@argzero, s32 *, @fieldoff) = 1;
        @callee({args});
        @result = 1;
    }
    return @result;
";
const STORE_OWNER: &str = "M2C_FIELD(&@global, void **, @owneroff) = @argzero;";
const STORE_SLOT: &str = "M2C_FIELD(&@global, void **, @slotoff) = @argone;";
const NUMBERS: [&str; 5] = ["flagoff", "fieldoff", "testoff", "owneroff", "slotoff"];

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
    let body = collapse(slice(&part.clean, part.opening + 1, end - 1));
    let mut found = None;
    'outer: for (order, _) in [((STORE_OWNER, STORE_SLOT), 0), ((STORE_SLOT, STORE_OWNER), 1)] {
        for (args, omitted) in [("@argzero, 0, 1, (char *)&@global + @slotoff", false), ("0, 1, (char *)&@global + @slotoff", true)] {
            let template = HEAD.replace("{stores}", &format!("{} {}", order.0, order.1)).replace("{args}", args);
            let sh = shape(&template, &NUMBERS);
            if let Some(hit) = sh.match_at(&body, 0) {
                found = Some((sh, hit, omitted));
                break 'outer;
            }
        }
    }
    let Some((sh, hit, omitted)) = found else { return none };
    let m = |k: &str| group(&body, &hit, sh.names[k]).to_vec();
    let ms = |k: &str| st(&m(k));
    let sig = re(&format!(
        r"\bs32\s+{}\s*\(\s*void\s*\*\s*{}\s*,\s*void\s*\*\s*{}\s*\)\s*$",
        e(name),
        e(&m("argzero")),
        e(&m("argone"))
    ))
    .search(slice(&part.clean, 0, part.opening), 0);
    let roles: Vec<Text> = ["result", "global", "argzero", "argone", "callee"].iter().map(|k| m(k)).collect();
    let Some(sig) = sig else { return none };
    if (0..roles.len()).any(|i| roles[..i].contains(&roles[i])) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let slot = re(&format!(r"lui \$a3, %hi\((?P<name>{IDENT})\)\naddiu \$a3, \$a3, %lo\((?P=name)\)")).search(&target, 0);
    let owner = re(&format!(r"lui \$at, %hi\((?P<name>{IDENT})\)\nsw \$a0, %lo\((?P=name)\)\(\$at\)\nsw \$a1, \(\$a3\)")).search(&target, 0);
    let flag = re(&format!(r"lui \$at, %hi\((?P<name>{IDENT})\)\nsb \$v0, %lo\((?P=name)\)\(\$at\)")).search(&target, 0);
    let (Some(slot), Some(owner), Some(flag)) = (slot, owner, flag) else { return none };
    let Some(base) = resolve(&m("global")) else { return none };
    for (hit, off) in [(&slot, "slotoff"), (&owner, "owneroff"), (&flag, "flagoff")] {
        if resolve(group(&target, hit, 1)) != Some(base + integer(&m(off))?) {
            return none;
        }
    }
    let (field, test) = (integer(&m("fieldoff"))?, integer(&m("testoff"))?);
    let (slotoff, owneroff, flagoff) = (integer(&m("slotoff"))?, integer(&m("owneroff"))?, integer(&m("flagoff"))?);
    let inside = |v: i128, lo: i128| lo <= v && v < lo + 4;
    if !((0..=32767).contains(&field) && (0..=32767).contains(&test) && (slotoff - owneroff).abs() >= 4 && !inside(flagoff, slotoff) && !inside(flagoff, owneroff)) {
        return none;
    }
    let callee = ms("callee");
    let ce = e(&m("callee"));
    let call = rx(
        &[&cs(&format!(r"sw \$a2, {field}\(\$a0\)\nlbu \$v0, {test}\(\$a1\).*?move \$a1, \$zero\nsw \$a2, {field}\(\$a0\)\njal {ce}\nnop"))],
        DOTALL,
    );
    if call.search(&target, 0).is_none() {
        return none;
    }
    // The first incoming argument is still in $a0 at the call.
    let needle = cs(&format!("jal {callee}"));
    let at = (0..target.len()).find(|&i| target[i..].starts_with(&needle))?;
    let before_call = &target[..at];
    if super::pattern_repairs::contains(before_call, "jal ")
        || re_m(r"^(?!(?:s[bhwd]|b\w*|j\w*)\s)[a-z][\w.]*\s+\$a0\s*,").search(before_call, 0).is_some()
    {
        return none;
    }
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let context = blank(&all);
    let macros: Vec<Text> =
        re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|h| group(&context, h, 1).to_vec()).collect();
    let mut watched = roles.clone();
    for s in ["s32", "s8", "u8", "M2C_UNK", "__repair_slot"] {
        watched.push(cs(s));
    }
    if macros.iter().any(|x| watched.contains(x))
        || re(r"\b__repair_slot\b").search(&context, 0).is_some()
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
    {
        return none;
    }
    for (typ, expected) in [("s32", r"(?:signed\s+)?int"), ("s8", r"(?:signed\s+)?char"), ("u8", r"unsigned\s+char"), ("M2C_UNK", r"s32")] {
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
    if re(&format!(r"\bextern\s+(?:s32|M2C_UNK)\s+{}\s*;", e(&m("global")))).search(&context, 0).is_none() {
        return none;
    }
    let mut edits = vec![];
    if omitted {
        let callee_call = format!(r"\b{ce}\s*\(");
        if re(&callee_call).search(header, 0).is_some() || re(&callee_call).find_all(&part.clean).len() != 2 {
            return none;
        }
        let prototype = re(&format!(r"\bM2C_UNK\s+{ce}\s*\(\s*M2C_UNK\s*,\s*M2C_UNK\s*,\s*void\s*\*\s*\)\s*;"));
        let sig_start = sig[0].unwrap();
        let declarations = finditer(&prototype, &part.clean, 0, sig_start);
        if declarations.len() != 1 {
            return none;
        }
        edits.push((declarations[0][0].unwrap(), declarations[0][1].unwrap(), cs(&format!("M2C_UNK {callee}();"))));
    }
    let (g, a, b, result) = (ms("global"), ms("argzero"), ms("argone"), ms("result"));
    let (slotoff_s, owneroff_s, flagoff_s, fieldoff_s, testoff_s) = (ms("slotoff"), ms("owneroff"), ms("flagoff"), ms("fieldoff"), ms("testoff"));
    let replacement = format!(
        "
    s32 {result};
    void **__repair_slot;
    __repair_slot = (void **)((char *)&{g} + {slotoff_s});
    M2C_FIELD(&{g}, void **, {owneroff_s}) = {a};
    *__repair_slot = {b};
    M2C_FIELD(&{g}, s8 *, {flagoff_s}) = 1;
    M2C_FIELD({a}, s32 *, {fieldoff_s}) = 1;
    {result} = 0;
    if (M2C_FIELD({b}, u8 *, {testoff_s}) != 0) {{
        M2C_FIELD(&{g}, void **, {owneroff_s}) = {a};
        *__repair_slot = {b};
        M2C_FIELD({a}, volatile s32 *, {fieldoff_s}) = 1;
        {callee}({a}, 0, 1, __repair_slot);
        {result} = 1;
    }}
    return {result};
"
    );
    edits.push((part.opening + 1, end - 1, cs(&replacement)));
    Some(vec![(FAMILY.to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_call_slot_setup.variants" => {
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
