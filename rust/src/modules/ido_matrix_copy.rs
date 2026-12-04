//! ido_matrix_copy.py: put an IDO unrolled float matrix copy back into typed nested loops.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `Err(())` (answered `ni`) where the Python raises
//! (`abi_register_names`, or a hexadecimal digit `int` reads that is not ASCII / beyond 128 bits).
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, re, span};
use super::shared_default_drafts::instructions;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "ido_unrolled_matrix_copy";

const SOURCE: &str = "
    s32 @row; void *@next; void *@third; void *@from; void *@to;
    @from = @source; @row = 0; @to = @dest;
    do { @next = @from + 4;
    M2C_FIELD(@to, f32 *, 0) = (f32) M2C_FIELD(@from, f32 *, 0);
    @third = @next + 4;
    M2C_FIELD(@to, f32 *, 4) = (f32) M2C_FIELD(@from, f32 *, 4);
    M2C_FIELD(@to, f32 *, 8) = (f32) M2C_FIELD(@next, f32 *, 4);
    @row += 1; @from = @third + 4 + 4; @to += 0x10;
    M2C_FIELD(@to, f32 *, -4) = (f32) M2C_FIELD(@third, f32 *, 4);
    } while (@row != 4);
    return @dest;
";

const TARGET: &str = "or $v0, $zero, $zero
or $a2, $a0, $zero
addiu $a3, $zero, 4
or $v1, $a1, $zero
lwc1 $ft0, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $ft0, 0($a2)
lwc1 $ft1, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $ft1, 4($a2)
lwc1 $ft2, 0($v1)
addiu $a1, $a1, 4
or $v1, $a1, $zero
swc1 $ft2, 8($a2)
lwc1 $ft3, 0($v1)
addiu $v0, $v0, 1
addiu $a1, $a1, 4
addiu $a2, $a2, 16
bne $v0, $a3, @3
swc1 $ft3, -4($a2)
jr $ra
or $v0, $a0, $zero";

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    if asm.is_empty() || !contains(asm, "swc1") || !contains(asm, "lwc1") {
        return Ok(false);
    }
    let (lines, labels) = instructions(asm)?;
    if lines.len() != 24 {
        return Ok(false);
    }
    let mut rows = normalized_integer_lines(&lines).ok_or(())?;
    // rows[20].rpartition(', ')
    let r20 = rows[20].clone();
    let sep = cs(", ");
    let (branch, label): (Text, Text) = match r20.windows(2).rposition(|w| w == &sep[..]) {
        Some(p) => (r20[..p].to_vec(), r20[p + 2..].to_vec()),
        None => (vec![], r20.clone()),
    };
    let Some(at) = labels.get(&label) else { return Ok(false) };
    let mut r = branch;
    r.extend(cs(&format!(", @{at}")));
    rows[20] = r;
    for row in rows.iter_mut() {
        for (reg, alias) in [(4, "ft0"), (6, "ft1"), (8, "ft2"), (10, "ft3")] {
            *row = sub(&re(&format!(r"\$f{reg}\b")), row, &cs(&format!("${alias}")));
        }
    }
    let joined: Text = rows.join(&'\n');
    Ok(joined == cs(TARGET))
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if source.is_empty() || !contains(source, "M2C_FIELD(") || contains(&both, "_m2c_copy_") || !applies(asm)? {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let Some(closing) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return Ok(None) };
    let e: String = escape(name).iter().collect();
    let sig = re(&format!(r"\bvoid \*{e}\(void \*(?P<dest>{IDENT}), void \*(?P<src>{IDENT})\)\s*$"));
    let head = &part.clean[..part.opening];
    let Some(sg) = sig.search(head, 0) else { return Ok(None) };
    let mut probe = header.to_vec();
    probe.extend_from_slice(&part.clean[..sg[0].unwrap()]);
    if re(&format!(r"\b{e}\s*\(")).search(&probe, 0).is_some() {
        return Ok(None);
    }
    let sh = shape(SOURCE, &[]);
    let w = words(&part.clean[part.opening + 1..closing.saturating_sub(1).max(part.opening + 1)]);
    let Some(m) = sh.match_at(&w, 0) else { return Ok(None) };
    let (dest, srcn) = (group(head, &sg, sig.names["dest"]).to_vec(), group(head, &sg, sig.names["src"]).to_vec());
    if group(&w, &m, sh.names["dest"]) != &dest[..] || group(&w, &m, sh.names["source"]) != &srcn[..] {
        return Ok(None);
    }
    let (n, dst, src) = (name.iter().collect::<String>(), dest.iter().collect::<String>(), srcn.iter().collect::<String>());
    let text = format!(
        "f32 *{n}(f32 (*{dst})[4], f32 *{src}) {{
    int _m2c_copy_row, _m2c_copy_col;
    f32 *_m2c_copy_word;

    /* IDO schedules the cursor advances differently when these start on separate lines. */
    for (_m2c_copy_row = 0; _m2c_copy_row < 4; _m2c_copy_row++) {{ for (_m2c_copy_col = 0; _m2c_copy_col < 4; _m2c_copy_col++) {{
        _m2c_copy_word = {src}++;
        {dst}[_m2c_copy_row][_m2c_copy_col] = *_m2c_copy_word;
    }} }}
    return (f32 *){dst};
}}"
    );
    let _ = span;
    Ok(Some(edit(source, &[(sg[0].unwrap(), closing, cs(&text))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_matrix_copy.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "ido_matrix_copy.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(r) => opt(r, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
