//! measured_mmio_polling.py: recover a measured two-stage word polling sequence from a KMC draft.
//! `applies(asm)` and `rewrite(source, name, asm, header='')`; `None` (outer) where Python's `int()` raises
//! or `abi_register_names` hands over (a non-ASCII digit after `$`).
use super::csource::{splitlines, strip, sub};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::abi_register_names;
use super::pattern_repairs::{contains, group, re, re_m, rstrip, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Match = Vec<Option<usize>>;
const REG: &str = r"\$\w+";
const LABEL: &str = r"\.L\w+";
const MMIO: &str = r"0xA[45][0-9A-Fa-f]{6}";
const ZERO: &str = r"(?:0x0|0)?";
const STATUS: &str = "__m2c_poll_status";
const CAST: &str = r"\((?:volatile )?(?:s32|u32|void) \*\)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn poll_rx() -> Regex {
    re(&format!(
        "(?m)^andi (?P<test>{REG}), (?P<word>{REG}), (?P<mask>{NUMBER})\\n\
beqz (?P=test), (?P<exit>{LABEL})\\n\
lui (?P<base>{REG}), \\((?P<addr>{MMIO}) >> 16\\)\\n\
ori (?P=base), (?P=base), \\((?P=addr) & 0xFFFF\\)\\n\
(?P<loop>{LABEL}):\\nlw (?P=word), {ZERO}\\((?P=base)\\)\\n\
andi (?P=test), (?P=word), (?P=mask)\\n\
bnez (?P=test), (?P=loop)\\nnop\\n(?P=exit):$"
    ))
}

fn draft_rx() -> Regex {
    re(&format!(
        r"(?:void \*(?P<saved>{IDENT}); (?:void \*(?P<ghost>{IDENT}); )?(?P=saved) = M2C_FIELD\(&(?P<base>{IDENT}), (?:s32 \*|u8 \*\*), (?P<baseoff>{NUMBER})\) \+ (?P<addend>{NUMBER}); if \(\*{CAST}(?P<status>{MMIO}) & (?P<mask>{NUMBER})\) {{ do {{ }} while \(\*{CAST}(?P=status) & (?P=mask)\); }} \*{CAST}(?P<output>{MMIO}) = M2C_FIELD\((?P=saved), s32 \*, (?P<field>{NUMBER})\) \| (?P<bit>{NUMBER}); (?:(?P=ghost) = \(void \*\)(?P<setup>{MMIO}); )?if \(\*{CAST}(?P=status) & (?P=mask)\) {{ (?:(?P=ghost) = \(void \*\)(?P<ghost_update>(?P=status)); )?do {{ }} while \(\*{CAST}(?P=status) & (?P=mask)\); }} \*{CAST}(?P=output) = (?:\(s32\) )?M2C_FIELD\((?P=saved), s32 \*, (?P=field)\); (?P<callee>{IDENT})\((?P<args>(?P=ghost), (?P=output), (?P=saved))?\); \*{CAST}(?P=status) = (?P<ack>{NUMBER}); (?P<maskvar>{IDENT}) \|= (?P<flags>{NUMBER});)\Z"
    ))
}

fn num(a: &[char]) -> Result<i128, ()> {
    integer(a).ok_or(())
}

fn split_squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_evidence(asm)`: `Ok(None)` when it does not apply, `Err` where Python's twin must answer.
fn evidence(asm: &[char]) -> Result<Option<(Text, Vec<Match>)>, ()> {
    if !contains(asm, "andi") || !contains(asm, "bnez") || !contains(asm, " >> 16)") {
        return Ok(None);
    }
    let named = abi_register_names(asm).ok_or(())?;
    let comments = re(r"/\*.*?\*/|#.*");
    let rows: Vec<Text> = splitlines(&named).into_iter().map(|row| split_squash(&sub(&comments, row, &[]))).filter(|r| !r.is_empty()).collect();
    let text: Text = rows.join(&'\n');
    let poll = poll_rx();
    let loops = poll.find_all(&text);
    let g = |m: &Match, n: &str| group(&text, m, poll.names[n]).to_vec();
    if loops.len() != 2 || g(&loops[0], "addr") != g(&loops[1], "addr") || g(&loops[0], "mask") != g(&loops[1], "mask") {
        return Ok(None);
    }
    let first = &loops[0];
    let (addr, word) = (st(&g(first, "addr")), st(&escape(&g(first, "word"))));
    let pre = re(&format!(
        r"(?m)^lui (?P<base>{REG}), \({addr} >> 16\)\nori (?P=base), (?P=base), \({addr} & 0xFFFF\)\nsw \$ra, {NUMBER}\(\$sp\)\nlw {word}, {ZERO}\((?P=base)\)\naddiu \$a2, {REG}, {NUMBER}\n\Z"
    ));
    if pre.search(&text[..first[0].unwrap()], 0).is_none() {
        return Ok(None);
    }
    Ok(Some((text, loops)))
}

pub fn applies(asm: &[char]) -> Result<bool, ()> {
    Ok(evidence(asm)?.is_some())
}

fn stores(draft: &Match, drx: &Regex, dtext: &[char], loops: &[Match], asm: &[char], prx: &Regex) -> Result<bool, ()> {
    let d = |n: &str| st(group(dtext, draft, drx.names[n]));
    let output = d("output");
    let before = &asm[..loops[0][0].unwrap()];
    let between = &asm[loops[0][1].unwrap()..loops[1][0].unwrap()];
    let last = &asm[loops[1][1].unwrap()..];
    let base_expr = format!(r"{} \+ ({NUMBER})", d("base"));
    let binding = re_m(&format!(r"^lui (?P<base>{REG}), %hi\((?P<expr>{base_expr})\)\nlw (?P=base), %lo\((?P=expr)\)\((?P=base)\)$"));
    let Some(b) = binding.search(before, 0) else { return Ok(false) };
    if num(group(before, &b, 3))? != num(&cs(&d("baseoff")))? {
        return Ok(false);
    }
    let bbase = st(&escape(group(before, &b, binding.names["base"])));
    let initial = re_m(&format!(r"^addiu \$a2, {bbase}, ({NUMBER})$"));
    let Some(i) = initial.search(before, 0) else { return Ok(false) };
    if num(group(before, &i, 1))? != num(&cs(&d("addend")))? {
        return Ok(false);
    }
    let status = d("status");
    let word1 = st(&escape(group(asm, &loops[1], prx.names["word"])));
    let first_rx = re_m(&format!(
        r"^lui (?P<reg>{REG}), \({output} >> 16\)\nori (?P=reg), (?P=reg), \({output} & 0xFFFF\)\nlui (?P<status>{REG}), \({status} >> 16\)\nlw (?P<word>{REG}), (?P<field>{NUMBER})\(\$a2\)\nori (?P=status), (?P=status), \({status} & 0xFFFF\)\nlui (?P<bitreg>{REG}), \((?P<bit>{NUMBER}) >> 16\)\nor (?P=word), (?P=word), (?P=bitreg)\nsw (?P=word), {ZERO}\((?P=reg)\)\nlw {word1}, {ZERO}\((?P=status)\)\n\Z"
    ));
    let second_rx = re_m(&format!(
        r"^lw (?P<word>{REG}), (?P<field>{NUMBER})\(\$a2\)\nlui (?P<reg>{REG}), \({output} >> 16\)\nori (?P=reg), (?P=reg), \({output} & 0xFFFF\)\njal {}\nsw (?P=word), {ZERO}\((?P=reg)\)$",
        d("callee")
    ));
    let first = first_rx.search(between, 0);
    let second = second_rx.search(last, 0);
    let (Some(first), Some(second)) = (first, second) else { return Ok(false) };
    let field = num(&cs(&d("field")))?;
    if num(group(between, &first, first_rx.names["field"]))? != field || num(group(last, &second, second_rx.names["field"]))? != field {
        return Ok(false);
    }
    if num(group(between, &first, first_rx.names["bit"]))? != num(&cs(&d("bit")))? {
        return Ok(false);
    }
    let ack = re_m(&format!(
        r"^lui (?P<reg>{REG}), \({status} >> 16\)\nori (?P=reg), (?P=reg), \({status} & 0xFFFF\)\n(?:[^\n]*\n){{0,6}}addiu (?P<value>{REG}), \$zero, ({NUMBER})\nsw (?P=value), {ZERO}\((?P=reg)\)$"
    ));
    let rest = &last[second[1].unwrap()..];
    match ack.search(rest, 0) {
        Some(a) => Ok(num(group(rest, &a, 3))? == num(&cs(&d("ack")))?),
        None => Ok(false),
    }
}

pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Result<Option<Text>, ()> {
    let both: Text = [source, header].concat();
    if !contains(source, "*(") || contains(&both, STATUS) {
        return Ok(None);
    }
    let Some((text, loops)) = evidence(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    if re(&format!(r"\bvoid\s+{}\(void\)\s*$", st(&escape(name)))).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(None);
    }
    let end = rstrip(&part.clean[..part.end]).len().wrapping_sub(1);
    let inner = if end > part.opening + 1 && end <= part.clean.len() { &part.clean[part.opening + 1..end] } else { &[][..] };
    let drx = draft_rx();
    let squashed = split_squash(inner);
    let Some(draft) = drx.match_at(&squashed, 0) else { return Ok(None) };
    let d = |n: &str| -> Option<Text> {
        let k = drx.names[n];
        match (draft[2 * k], draft[2 * k + 1]) {
            (Some(a), Some(b)) => Some(squashed[a..b].to_vec()),
            _ => None,
        }
    };
    let prx = poll_rx();
    let l0 = |n: &str| group(&text, &loops[0], prx.names[n]).to_vec();
    let draft_text = |n: &str| d(n).unwrap();
    if d("output") == d("status") || d("status").as_deref() != Some(&l0("addr")[..]) {
        return Ok(None);
    }
    if num(&draft_text("mask"))? != num(&l0("mask"))? || !stores(&draft, &drx, &squashed, &loops, &text, &prx)? {
        return Ok(None);
    }
    let truthy = |n: &str| d(n).map_or(false, |t| !t.is_empty());
    let ghost = truthy("ghost");
    if ["args", "setup", "ghost_update"].iter().any(|k| truthy(k) != ghost) {
        return Ok(None);
    }
    if d("ghost") == d("saved") {
        return Ok(None);
    }
    let mut patches: Vec<Edit> = vec![];
    let callee = st(&draft_text("callee"));
    if truthy("args") {
        let proto = re_m(&format!(r"^M2C_UNK {callee}\(void \*, M2C_UNK, void \*\);[ \t]*/\* extern \*/[ \t]*$"));
        let Some(p) = proto.search(&source[..part.opening], 0) else { return Ok(None) };
        if re(&format!(r"\b{callee}\b")).search(header, 0).is_some() {
            return Ok(None);
        }
        patches.push((p[0].unwrap(), p[1].unwrap(), cs(&format!("void {callee}(void);"))));
    }
    let g = |n: &str| st(&draft_text(n));
    let (saved, status, output) = (g("saved"), g("status"), g("output"));
    let poll = format!(
        "    {STATUS} = *(volatile u32 *){status};\n    if ({STATUS} & {mask}) {{\n        do {{\n            {STATUS} = *(volatile u32 *){status};\n        }} while ({STATUS} & {mask});\n    }}\n",
        mask = g("mask")
    );
    let body = format!(
        "\n    void *{saved};\n    u32 {STATUS};\n\n    {saved} = M2C_FIELD(&{base}, u8 **, {baseoff}) + {addend};\n{poll}    *(volatile u32 *){output} = M2C_FIELD({saved}, s32 *, {field}) | {bit};\n{poll}    *(volatile u32 *){output} = (s32) M2C_FIELD({saved}, s32 *, {field});\n    {callee}();\n    *(volatile u32 *){status} = {ack};\n    {maskvar} |= {flags};\n",
        base = g("base"), baseoff = g("baseoff"), addend = g("addend"), field = g("field"), bit = g("bit"), ack = g("ack"), maskvar = g("maskvar"), flags = g("flags")
    );
    patches.push((part.opening + 1, end, cs(&body)));
    let _ = strip;
    Ok(Some(edit(source, &patches)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{b, s, text};
    match name {
        "measured_mmio_polling.applies" => Some(match applies(&text(a[0])) {
            Ok(v) => b(v),
            Err(()) => "ni".to_string(),
        }),
        "measured_mmio_polling.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(Some(t)) => s(&t),
                Ok(None) => "none".to_string(),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
