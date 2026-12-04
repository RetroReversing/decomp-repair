//! aligned_allocator_request.py: recover a staged rounded request and the O32 allocator argument positions.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `Err(())` (answered `ni`) where the Python raises
//! (`abi_register_names`) or a hexadecimal literal passes 128 bits.
use super::csource::sub_with;
use super::integer_repair_support::{edit, view};
use super::large_stack_drafts::shape;
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{contains, group, py_int, re, re_m, span};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const TARGET: &str = r"lw \$v0, 16\(\$sp\)
mult \$a3, \$v0
mflo \$a3
lw \$v1, 8\(\$a2\)
lw \$v0, 0\(\$a2\)
addiu \$a0, \$zero, -16
lw \$a1, 4\(\$a2\)
addu \$v0, \$v0, \$v1
addiu \$a3, \$a3, 15
and \$a3, \$a3, \$a0
addu \$a0, \$a1, \$a3
sltu \$v0, \$v0, \$a0
bnez \$v0, (?P<exit>\.L\w+)
move \$t0, \$zero
move \$t0, \$a1
sw \$a0, 4\(\$a2\)
(?P=exit):
jr \$ra
move \$v0, \$t0";

const DRAFT: &str = "
    u32 @end;
    u32 @start;
    u32 @result;
    @start = M2C_FIELD(arg2, u32 *, 4);
    @end = @start + (((arg3 * arg4) + 0xF) & ~0xF);
    @result = 0;
    if ((u32) (M2C_FIELD(arg2, s32 *, 0) + M2C_FIELD(arg2, s32 *, 8)) >= @end) {
        @result = @start;
        M2C_FIELD(arg2, u32 *, 4) = @end;
    }
    return @result;
";

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    if !contains(asm, "sltu") || !contains(asm, "mflo") {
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
    let hex = re(r"(?<!\w)-?0x[0-9a-fA-F]+\b");
    let mut bad = false;
    let text = sub_with(&hex, &text, |t, m| {
        let (a, b) = span(m, 0);
        match py_int(&t[a..b], 16) {
            Some(v) => cs(&v.to_string()),
            None => {
                bad = true;
                vec![]
            }
        }
    });
    if bad {
        return Err(());
    }
    Ok(fullmatch(&[&cs(TARGET)], 0, &text).is_some())
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let size = "__repair_alloc_size";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if contains(&both, size) || !contains(source, "M2C_FIELD") || !applies(asm)? {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let e: String = escape(name).iter().collect();
    let sig = re(&format!(
        r"\bu32\s+{e}\((?P<args>(?:s32 arg0, s32 arg1, )?void \*arg2, s32 arg3, s32 arg4)\)\s*$"
    ));
    let head = &part.clean[..part.opening];
    let signature = sig.search(head, 0);
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start) else {
        return Err(());
    };
    let sh = shape(DRAFT, &[]);
    let w = words(&part.clean[start..end]);
    let (Some(signature), Some(draft)) = (signature, sh.match_at(&w, 0)) else { return Ok(None) };
    let g = |k: &str| -> String { group(&w, &draft, sh.names[k]).iter().collect() };
    let (dend, dstart, dres) = (g("end"), g("start"), g("result"));
    if dend == dstart || dend == dres || dstart == dres {
        return Ok(None);
    }
    let body = format!(
        "
    u32 {dend};
    u32 {dstart};
    u32 {dres};
    u32 {size};

    {size} = ((arg3 * arg4) + 0xF) & -0x10;
    {dstart} = M2C_FIELD(arg2, u32 *, 4);
    {dend} = {dstart} + {size};
    {dres} = 0;
    if ((u32) (M2C_FIELD(arg2, s32 *, 0) + M2C_FIELD(arg2, s32 *, 8)) >= {dend}) {{
        {dres} = {dstart};
        M2C_FIELD(arg2, u32 *, 4) = {dend};
    }}
    return {dres};
"
    );
    let (a, b) = span(&signature, sig.names["args"]);
    let args = cs("s32 arg0, s32 arg1, void *arg2, s32 arg3, s32 arg4");
    Ok(Some(edit(source, &[(a, b, args), (start, end, cs(&body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "aligned_allocator_request.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "aligned_allocator_request.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(r) => opt(r, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
