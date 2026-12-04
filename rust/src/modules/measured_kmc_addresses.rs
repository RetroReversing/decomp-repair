//! measured_kmc_addresses.py: KMC source lifetimes for measured address and call operands. Public: [`variants`]
//! (`flags` defaults to empty). `None` from it: `mips::normalized_integer_lines` hands over (a non-ASCII hex digit), or a
//! literal does not fit 128 bits; the Python answers those.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const NORMALIZE_TARGET: &str = "lwc1 $f6, ($a0)\nmul.s $f4, $f6, $f6\nlwc1 $f0, 4($a0)\nmul.s $f0, $f0, $f0\nlwc1 $f2, 8($a0)\nmul.s $f2, $f2, $f2\nadd.s $f4, $f4, $f0\nadd.s $f4, $f4, $f2\nsqrt.s $f2, $f4\nmtc1 $zero, $f0\nnop\nc.eq.s $f2, $f0\nnop\nnop\nbc1fl @\ndiv.s $f4, $f6, $f2\nlui $at, 16256\nmtc1 $at, $f2\nnop\ndiv.s $f4, $f6, $f2\nswc1 $f4, ($a1)\nlwc1 $f0, 4($a0)\ndiv.s $f0, $f0, $f2\nswc1 $f0, 4($a1)\nlwc1 $f0, 8($a0)\ndiv.s $f0, $f0, $f2\nswc1 $f0, 8($a1)\njr $ra\nmov.s $f0, $f2";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// A compiled pattern matched against the whole text (`re.fullmatch`).
fn full(p: &str) -> Regex {
    rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0)
}

/// `m['name']`.
fn named<'a>(r: &Regex, t: &'a [char], m: &Caps, name: &str) -> Option<&'a [char]> {
    let k = *r.names.get(name)?;
    match (m.get(2 * k).copied().flatten(), m.get(2 * k + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn nspan(r: &Regex, m: &Caps, name: &str) -> (usize, usize) {
    let k = r.names[name];
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}

fn words(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn has(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// `_member_byte_add_order(source, name, header, rows, flags)`.
fn member_byte_add_order(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], flags: &[Text]) -> Option<Text> {
    let flag = |f: &str| flags.iter().any(|x| *x == cs(f));
    if !flag("-mgp32") || flag("-mgp64") || flag("-mabi=64") || flag("-mabi=n32") {
        return None;
    }
    let add = full(r"addu (\$\w+), (\$\w+), (\$\w+)");
    let mut swaps: Vec<([Text; 3], usize)> = vec![];
    for (mark, left, right) in rows {
        if *mark != cs("r") {
            continue;
        }
        let (Some(t), Some(a)) = (add.match_at(left, 0), add.match_at(right, 0)) else { continue };
        let tg: Vec<Text> = (1..=3).map(|k| group(left, &t, k).to_vec()).collect();
        let ag: Vec<Text> = (1..=3).map(|k| group(right, &a, k).to_vec()).collect();
        if tg[1] != tg[2] && tg[0] == ag[0] && tg[1] == ag[2] && tg[2] == ag[1] {
            let key = [tg[0].clone(), tg[1].clone(), tg[2].clone()];
            match swaps.iter_mut().find(|(k, _)| *k == key) {
                Some(s) => s.1 += 1,
                None => swaps.push((key, 1)),
            }
        }
    }
    if swaps.len() != 1 || !(2..=8).contains(&swaps[0].1) {
        return None;
    }
    let count = swaps[0].1;
    let part = view(source, name)?;
    let pattern = re(&format!(
        r"(?P<offset>{IDENT})\s*\+\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<base>{IDENT}\s*->\s*{IDENT})\s*\)"
    ));
    let sites = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if sites.len() != count {
        return None;
    }
    let offsets: Vec<&[char]> = sites.iter().map(|h| named(&pattern, &part.clean, h, "offset").unwrap()).collect();
    if offsets.iter().any(|o| *o != offsets[0]) {
        return None;
    }
    let offset = offsets[0].to_vec();
    let member_of = |h: &Caps| -> Text {
        let b = named(&pattern, &part.clean, h, "base").unwrap();
        let at = (0..b.len().saturating_sub(1)).find(|&i| b[i] == '-' && b[i + 1] == '>').unwrap();
        strip(&b[at + 2..]).to_vec()
    };
    let member = member_of(&sites[0]);
    if sites.iter().any(|h| member_of(h) != member) {
        return None;
    }
    let declared = re_m(&format!(r"^[ \t]*(?:s32|u32|int)\s+{}\s*;", e(&offset))).find_all(part.body()).len();
    if declared != 1 {
        return None;
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(slice(&part.clean, 0, part.opening));
    if re(&format!(r"\b{IDENT}\s*\*\s*{}\s*;", e(&member))).search(&context, 0).is_none()
        || re_m(&format!(r"^[ \t]*#\s*define\s+(?:{}|u32)\b", e(&offset))).search(&context, 0).is_some()
    {
        return None;
    }
    let comment = re(r"/[*/]");
    if sites.iter().any(|h| comment.search(&source[h[0].unwrap()..h[1].unwrap()], 0).is_some()) {
        return None;
    }
    let edits: Vec<Edit> = sites
        .iter()
        .map(|h| {
            let (bs, be) = nspan(&pattern, h, "base");
            let mut t = cs("(u32)");
            t.extend_from_slice(&offset);
            t.extend(cs(" + (u32)"));
            t.extend_from_slice(&source[bs..be]);
            (h[0].unwrap(), h[1].unwrap(), t)
        })
        .collect();
    Some(edit(source, &edits))
}

fn protected(name: &[char], header: &[char], earlier: &[char]) -> bool {
    let mut all = header.to_vec();
    all.extend_from_slice(earlier);
    re(&format!(r"\b{}\s*\(", e(name))).search(&all, 0).is_some()
}

struct Target<'a> {
    rx: Regex,
    text: &'a [char],
    caps: Caps,
}

impl Target<'_> {
    fn get(&self, name: &str) -> Text {
        named(&self.rx, self.text, &self.caps, name).unwrap().to_vec()
    }
}

fn int10(t: &[char]) -> Option<i128> {
    py_int(t, 10)
}

/// `_normalize`.
fn normalize(part: &View, name: &[char], header: &[char], end: usize) -> Option<Option<Text>> {
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bf32\s+{}\(void \*({IDENT}), void \*({IDENT})\)\s*$", e(name)));
    let Some(sig) = sig_re.search(head, 0) else { return Some(None) };
    if protected(name, header, &head[..sig[0].unwrap()]) {
        return Some(None);
    }
    let template = shape(
        "f32 @x; f32 @y; f32 @z; f32 @length; @x = M2C_FIELD(@src, f32 *, 0); @y = M2C_FIELD(@src, f32 *, 4); @z = M2C_FIELD(@src, f32 *, 8); @length = sqrtf((@x * @x) + (@y * @y) + (@z * @z)); if (@length == 0.0f) { @length = 1.0f; } M2C_FIELD(@dst, f32 *, 0) = (f32) (@x / @length); M2C_FIELD(@dst, f32 *, 4) = (f32) (M2C_FIELD(@src, f32 *, 4) / @length); M2C_FIELD(@dst, f32 *, 8) = (f32) (M2C_FIELD(@src, f32 *, 8) / @length); return @length;",
        &[],
    );
    let body = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(m) = template.match_at(&body, 0) else { return Some(None) };
    let (src, dst) = (group(head, &sig, 1).to_vec(), group(head, &sig, 2).to_vec());
    if named(&template, &body, &m, "src").unwrap() != src.as_slice() || named(&template, &body, &m, "dst").unwrap() != dst.as_slice() {
        return Some(None);
    }
    let (src, dst, n) = (st(&src), st(&dst), st(name));
    let (x, y, z, d, q) = ("__repair_address_x", "__repair_address_y", "__repair_address_z", "__repair_address_length", "__repair_address_quotient");
    let fixed = format!(
        "f32 {n}(f32 *{src}, f32 *{dst}) {{\n    f32 {x}, {d}, {y}, {z}, {q};\n    {x} = {src}[0];\n    {y} = {src}[1];\n    {z} = {src}[2];\n    {d} = {x} * {x} + {y} * {y};\n    {d} += {z} * {z};\n    {z} = __builtin_sqrtf({d});\n    if ({z} == 0.0f) {z} = 1.0f;\n    {d} = {x} / {z};\n    {dst}[0] = {d};\n    {q} = {z};\n    {dst}[1] = {src}[1] / {q};\n    {dst}[2] = {src}[2] / {z};\n    return {z};\n}}"
    );
    Some(Some(edit(&part.source, &[(sig[0].unwrap(), end, cs(&fixed))])))
}

/// `_indexed`.
fn indexed(part: &View, name: &[char], header: &[char], end: usize, t: &Target) -> Option<Option<Text>> {
    let base = t.get("base");
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", e(name))).search(head, 0) else { return Some(None) };
    if re(&format!(r"\b{}\b", st(&base))).search(header, 0).is_some() {
        return Some(None);
    }
    let decl = re_m(&format!(r"^extern s32 {};[ \t]*$", st(&base))).search(&head[..sig[0].unwrap()], 0);
    let index = group(head, &sig, 1).to_vec();
    let body = words(slice(&part.clean, part.opening + 1, end - 1));
    let pat = format!(
        r"return M2C_FIELD\(\({} \+ \(\({} & 0xFF\) \* (?P<stride>{NUMBER})\)\), s32 \*, (?P<offset>{NUMBER})\) == (?P<value>{NUMBER});",
        st(&base),
        st(&index)
    );
    let r = full(&pat);
    let (Some(decl), Some(m)) = (decl, r.match_at(&body, 0)) else { return Some(None) };
    let get = |n: &str| named(&r, &body, &m, n).unwrap().to_vec();
    let vals = [integer(&get("stride")), integer(&get("offset")), integer(&get("value"))];
    let want = [Some(24), int10(&t.get("field")), int10(&t.get("value"))];
    if vals.iter().any(|v| v.is_none()) || want[1].is_none() || want[2].is_none() {
        return None;
    }
    if vals != want {
        return Some(None);
    }
    let (b, i) = (st(&base), st(&index));
    let (off, val) = (st(&get("offset")), st(&get("value")));
    let fixed = format!(
        "\n    s8 *__repair_address_base;\n    s32 __repair_address_offset;\n    __repair_address_base = {b};\n    __repair_address_offset = ({i} & 0xFF) * 24;\n    return *(s32 *)(__repair_address_base + __repair_address_offset + {off}) == {val};\n"
    );
    Some(Some(edit(&part.source, &[(decl[0].unwrap(), decl[1].unwrap(), cs(&format!("extern s8 *{b};"))), (part.opening + 1, end - 1, cs(&fixed))])))
}

/// `_inline`.
fn inline(part: &View, name: &[char], header: &[char], end: usize, t: &Target) -> Option<Option<Text>> {
    let head = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", e(name))).search(head, 0) else { return Some(None) };
    if re_m(r"^\s*#\s*define\s+inline\b").search(header, 0).is_some() {
        return Some(None);
    }
    let (base, call) = (st(&t.get("base")), st(&t.get("call")));
    let idx = st(group(head, &sig, 1));
    let pat = format!(
        r"s32 (?P<local>{IDENT}); (?P=local) = \(s32\) \({idx} << (?P<left>{NUMBER})\) >> (?P<right>{NUMBER}); {call}\(M2C_FIELD\({base}, s32 \*, (?P<extra>{NUMBER})\) \+ \((?P=local) \+ (?P<bias>{NUMBER})\)\); return M2C_FIELD\(\((?P=local) \+ M2C_FIELD\({base}, s32 \*, (?P=extra)\)\), s32 \*, (?P=bias)\);"
    );
    let r = full(&pat);
    let body_text = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(m) = r.match_at(&body_text, 0) else { return Some(None) };
    let get = |n: &str| st(named(&r, &body_text, &m, n).unwrap());
    for k in ["left", "right", "extra", "bias"] {
        let (a, b) = (integer(&cs(&get(k))), int10(&t.get(k)));
        if a.is_none() || b.is_none() {
            return None;
        }
        if a != b {
            return Some(None);
        }
    }
    let add = "__repair_address_add";
    let helper = format!("static inline s32 {add}(s32 x, s32 y) {{ return x + y; }}\n");
    let (local, left, right, extra, bias) = (get("local"), get("left"), get("right"), get("extra"), get("bias"));
    let fixed = format!(
        "\n    s32 {local};\n    {local} = (s32) ({idx} << {left}) >> {right};\n    {call}(M2C_FIELD({base}, s32 *, {extra}) + {add}({local}, {bias}));\n    return M2C_FIELD({add}({local}, M2C_FIELD({base}, s32 *, {extra})), s32 *, {bias});\n"
    );
    Some(Some(edit(&part.source, &[(sig[0].unwrap(), sig[0].unwrap(), cs(&helper)), (part.opening + 1, end - 1, cs(&fixed))])))
}

/// `_forward`.
fn forward(part: &View, name: &[char], header: &[char], end: usize, t: &Target) -> Option<Option<Text>> {
    let head = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\bvoid\s+{}\(void \*({IDENT}), s32 ({IDENT})(?P<end>\))\s*$", e(name)));
    let Some(sig) = sig_re.search(head, 0) else { return Some(None) };
    if protected(name, header, &head[..sig[0].unwrap()]) {
        return Some(None);
    }
    let call = t.get("call");
    if protected(&call, header, &[]) {
        return Some(None);
    }
    let call_s = st(&call);
    let decl_re = re_m(&format!(r"^M2C_UNK {call_s}\(s32, s32, (?P<third>void \*)\);[^\n]*"));
    let Some(decl) = decl_re.search(head, 0) else { return Some(None) };
    let (obj, base) = (st(group(head, &sig, 1)), st(group(head, &sig, 2)));
    let field = e(&cs(&format!("M2C_FIELD({obj}, s32 *,")));
    let mut pat = format!(
        r"s32 (?P<ptr>{IDENT}); if \(M2C_FIELD\({obj}, u8 \*, (?P<flag>{NUMBER})\) == 0\) \{{ M2C_FIELD\({obj}, u8 \*, (?P=flag)\) = 1U; "
    );
    for off in [0, 4] {
        pat.push_str(&format!(r"{field} {off}\) = \(s32\) \({field} {off}\) \+ {base}\); "));
    }
    pat.push_str(&format!(r"(?P=ptr) = {field} 8\) \+ {base}; {field} 8\) = (?P=ptr); {call_s}\((?P=ptr), {base}, {obj}\); \}}"));
    let r = full(&pat);
    let body_text = words(slice(&part.clean, part.opening + 1, end - 1));
    let Some(m) = r.match_at(&body_text, 0) else { return Some(None) };
    let (a, b) = (integer(named(&r, &body_text, &m, "flag").unwrap()), int10(&t.get("flag")));
    if a.is_none() || b.is_none() {
        return None;
    }
    if a != b {
        return Some(None);
    }
    let ptr = st(named(&r, &body_text, &m, "ptr").unwrap());
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let use_re = re(&format!(r"{call_s}\({ptr}, {base}, (?P<arg>{obj})\);"));
    let Some(u) = use_re.search(inner, 0) else { return Some(None) };
    let (ua, ub) = nspan(&use_re, &u, "arg");
    let (a, b) = (part.opening + 1 + ua, part.opening + 1 + ub);
    let fresh = "__repair_address_forward";
    let (ds, de) = nspan(&decl_re, &decl, "third");
    let es = nspan(&sig_re, &sig, "end").0;
    Some(Some(edit(
        &part.source,
        &[(ds, de, cs("s32")), (es, es, cs(&format!(", s32 {fresh}"))), (a, b, cs(fresh))],
    )))
}

/// `variants(source, name, header, rows, flags=())`; `rows` are `(mark, expected, actual)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    if let Some(c) = member_byte_add_order(source, name, header, rows, flags) {
        if !c.is_empty() {
            return Some(vec![("measured_member_byte_add_order".to_string(), c)]);
        }
    }
    let changed = rows.iter().any(|(m, _, _)| *m != cs(" "));
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if !changed || ![11, 12, 20, 21, 22, 29].contains(&rows.len()) || has(&both, "__repair_address_") {
        return Some(vec![]);
    }
    let lines: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let ops = normalized_integer_lines(&lines)?;
    let branch = re(r"^(bc1fl|bnez \$v0,) \S+$");
    let fixed_ops: Vec<Text> = ops
        .iter()
        .map(|row| match branch.search(row, 0) {
            Some(m) => {
                let mut o = group(row, &m, 1).to_vec();
                o.extend(cs(" @"));
                o
            }
            None => row.clone(),
        })
        .collect();
    let target: Text = fixed_ops.join(&['\n'][..]);
    let flag = |f: &str| flags.iter().any(|x| *x == cs(f));
    let index_rx = full(&format!(
        r"lui \$v1, %hi\((?P<base>{IDENT})\)\nlw \$v1, %lo\((?P=base)\)\(\$v1\)\nandi \$a0, \$a0, 255\nsll \$v0, \$a0, 1\naddu \$v0, \$v0, \$a0\nsll \$v0, \$v0, 3\naddu \$v1, \$v1, \$v0\nlw \$v0, (?P<field>\d+)\(\$v1\)\nxori \$v0, \$v0, (?P<value>\d+)\njr \$ra\nsltiu \$v0, \$v0, 1"
    ));
    let inline_rx = full(&format!(
        r"lui \$v0, %hi\((?P<base>{IDENT})\)\nlw \$v0, %lo\((?P=base)\)\(\$v0\)\naddiu \$sp, \$sp, -24\nsw \$s0, 16\(\$sp\)\nsll \$s0, \$a0, (?P<left>\d+)\nsw \$ra, 20\(\$sp\)\nlw \$v0, (?P<extra>\d+)\(\$v0\)\nsra \$s0, \$s0, (?P<right>\d+)\naddiu \$a0, \$s0, (?P<bias>\d+)\njal (?P<call>{IDENT})\naddu \$a0, \$v0, \$a0\nlui \$v0, %hi\((?P=base)\)\nlw \$v0, %lo\((?P=base)\)\(\$v0\)\nlw \$v0, (?P=extra)\(\$v0\)\naddu \$s0, \$s0, \$v0\nlw \$v0, (?P=bias)\(\$s0\)\nlw \$ra, 20\(\$sp\)\nlw \$s0, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24"
    ));
    let forward_rx = full(&format!(
        r"addiu \$sp, \$sp, -24\nmove \$a3, \$a0\nsw \$ra, 16\(\$sp\)\nlbu \$v0, (?P<flag>\d+)\(\$a3\)\nbnez \$v0, @\nmove \$t0, \$a1\nlw \$v1, \(\$a3\)\nlw \$a1, 4\(\$a3\)\nlw \$a0, 8\(\$a3\)\naddiu \$v0, \$zero, 1\nsb \$v0, (?P=flag)\(\$a3\)\naddu \$v1, \$v1, \$t0\naddu \$a1, \$a1, \$t0\naddu \$a0, \$a0, \$t0\nsw \$a1, 4\(\$a3\)\nmove \$a1, \$t0\nsw \$v1, \(\$a3\)\njal (?P<call>{IDENT})\nsw \$a0, 8\(\$a3\)\nlw \$ra, 16\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, 24"
    ));
    enum Kind {
        Normalize,
        Indexed(Caps),
        Inline(Caps),
        Forward(Caps),
    }
    let (family, kind) = if flag("-ffast-math") && !flag("-fno-fast-math") && target == cs(NORMALIZE_TARGET) {
        ("staged_float_normalization", Kind::Normalize)
    } else if let Some(m) = index_rx.match_at(&target, 0) {
        ("staged_indexed_context", Kind::Indexed(m))
    } else if let Some(m) = inline_rx.match_at(&target, 0) {
        ("inline_staged_address_sum", Kind::Inline(m))
    } else if let Some(m) = forward_rx.match_at(&target, 0) {
        ("forwarded_third_record_argument", Kind::Forward(m))
    } else {
        return Some(vec![]);
    };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    let _ = blank;
    let candidate = match kind {
        Kind::Normalize => normalize(&part, name, header, end)?,
        Kind::Indexed(caps) => indexed(&part, name, header, end, &Target { rx: index_rx, text: &target, caps })?,
        Kind::Inline(caps) => inline(&part, name, header, end, &Target { rx: inline_rx, text: &target, caps })?,
        Kind::Forward(caps) => forward(&part, name, header, end, &Target { rx: forward_rx, text: &target, caps })?,
    };
    Some(match candidate {
        Some(c) if !c.is_empty() => vec![(family.to_string(), c)],
        _ => vec![],
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_addresses.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let flags: Vec<Text> = a.get(4).map_or(vec![], |f| items(f).iter().map(|x| text(x)).collect());
            match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &flags) {
                Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
                None => Some("ni".to_string()),
            }
        }
        _ => None,
    }
}
