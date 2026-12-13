//! measured_word_drafts.py: three untyped word-access shapes recovered from the target's MIPS instructions.
//! Keep-Python domain: `variants` answers `Err` only when a literal is beyond 128 bits (`integer` has no value).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const REG: &str = r"\$[a-z][a-z0-9]*";
const ZERO: &str = "(?:0x0|0)?";
const SHIFT: &str = "(?:0x2|2)";
const INDEX_SCALE: &str = "(?:0x4|4)";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn same_int(a: &[char], b: &[char]) -> R<bool> {
    match (integer(a), integer(b)) {
        (Some(x), Some(y)) => Ok(x == y),
        _ => Err(()),
    }
}

/// `_assembly(asm)`.
fn assembly(asm: &[char]) -> Text {
    let mut out: Text = vec![];
    for (k, line) in instructions(asm).iter().enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let mut first = true;
        for w in line.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
            if !first {
                out.push(' ');
            }
            first = false;
            out.extend_from_slice(w);
        }
    }
    out
}

fn contains(t: &[char], needle: &str) -> bool {
    st(t).contains(needle)
}

fn lookup(source: &[char], name: &[char], target: &[char], t: &[Option<usize>]) -> R<Option<Text>> {
    let Some(part) = view(source, name) else { return Ok(None) };
    let tg = |n: usize| grp(target, &t.to_vec(), n).unwrap().to_vec();
    let set = [tg(1), tg(3), tg(4), cs("$a0"), cs("$a1")];
    let mut uniq = set.to_vec();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 5 {
        return Ok(None);
    }
    let body = part.body();
    let p = re(&format!(
        r"\b({IDENT})\s*=\s*M2C_FIELD\(\s*({IDENT}),\s*void\s*\*\s*\*,\s*({NUMBER})\s*\);\s*M2C_FIELD\(\s*(?P=owner),\s*void\s*\*\s*\*,\s*({NUMBER})\s*\)\s*=\s*\(void\s*\*\)\s*\(\s*(?P=local)\s*\+\s*\*(\(\s*\(\s*\*\s*({IDENT})\s*\*\s*{INDEX_SCALE}\s*\)\s*\+\s*M2C_FIELD\(\s*(?P=local),\s*s32\s*\*,\s*({NUMBER})\s*\)\s*\))\s*\);\s*return\s+(?P=index)\s*\+\s*1\s*;"
    ).replace("(?P=owner)", r"\2").replace("(?P=local)", r"\1").replace("(?P=index)", r"\6"));
    let Some(c) = p.search(body, 0) else { return Ok(None) };
    let cg = |n: usize| grp(body, &c, n).unwrap().to_vec();
    // fields: object_offset (3 vs 2), store_offset (4 vs 6), table_offset (7 vs 5)
    for (mine, theirs) in [(3, 2), (4, 6), (7, 5)] {
        if !same_int(&cg(mine), &tg(theirs))? {
            return Ok(None);
        }
    }
    let signature = slice(&part.clean, 0, part.opening);
    let sp = re(&format!(r"\b{}\s*\(\s*void\s*\*\s*{}\s*,\s*u8\s*\*\s*{}\s*\)\s*$", e(name), st(&cg(2)), st(&cg(6))));
    if sp.search(signature, 0).is_none() {
        return Ok(None);
    }
    let at = part.opening + 1 + c[10].unwrap();
    Ok(Some(edit(source, &[(at, at, cs("(s32 *)"))])))
}

fn comparison(source: &[char], name: &[char], header: &[char], target: &[char], t: &[Option<usize>]) -> R<Option<Text>> {
    let (entry, score) = ("__repair_entry", "__repair_score");
    let Some(part) = view(source, name) else { return Ok(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    for local in [entry, score] {
        if re(&format!(r"\b{local}\b")).search(&both, 0).is_some() {
            return Ok(None);
        }
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(None) };
    let body = slice(&part.clean, part.opening + 1, end - 1);
    let tg = |n: usize| grp(target, &t.to_vec(), n).unwrap().to_vec();
    let symbol = tg(3);
    let mut uniq = vec![tg(1), tg(5), tg(2)];
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 3 {
        return Ok(None);
    }
    let Some(decl) = re(&format!(r"\s*void\s*\*\s*({IDENT})\s*;")).match_at(body, 0) else { return Ok(None) };
    let base = grp(body, &decl, 1).unwrap().to_vec();
    let decl_end = decl[1].unwrap();
    let rest = &body[decl_end..];
    let (b, sy) = (st(&base), st(&symbol));
    let pat = cs(&format!(
        r"\s*{b}\s*=\s*(\(char\s*\*\)\s*)?((?&){sy})\s*\+\s*({NUMBER})\s*;\s*(return\s+\(u32\)\s*\*\(\(\*({IDENT})\s*\*\s*{INDEX_SCALE}\)\s*\+\s*{b}\)\s*<\s*\(u32\)\s*\*\(\(\*({IDENT})\s*\*\s*{INDEX_SCALE}\)\s*\+\s*{b}\);)\s*"
    ));
    let Some(c) = fullmatch(&[&pat], 0, rest) else { return Ok(None) };
    let cg = |n: usize| grp(rest, &c, n);
    if !same_int(cg(3).unwrap(), &tg(4))? {
        return Ok(None);
    }
    let (second, first) = (cg(5).unwrap().to_vec(), cg(6).unwrap().to_vec());
    let sig = re(&format!(r"\b{}\s*\(\s*u8\s*\*\s*{}\s*,\s*u8\s*\*\s*{}\s*\)\s*$", e(name), st(&first), st(&second)));
    if sig.search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    let start = part.opening + 1 + decl_end;
    let (f, s2, bs) = (st(&first), st(&second), b.clone());
    let result = cs(&format!("{entry} = {bs} + (*{f} * 4);\n    return *(u32 *)({bs} + (*{s2} * 4)) < ({score} = *(u32 *){entry});"));
    let declaration = cs(&format!("\n    void *{entry};\n    u32 {score};"));
    let (rs, re_) = (c[8].unwrap(), c[9].unwrap());
    let mut edits = vec![(start, start, declaration), (start + rs, start + re_, result)];
    if cg(1).is_none() {
        let address = start + c[4].unwrap();
        edits.push((address, address, cs("(char *)")));
    }
    Ok(Some(edit(source, &edits)))
}

fn store(source: &[char], name: &[char], header: &[char], target: &[char]) -> Option<Text> {
    let p = re_m(&format!(r"^lui ({REG}), %hi\((D_A0000000)\)\nor \1, ({REG}), \1\nsw ({REG}), %lo\(\2\)\(\1\)$"));
    let sites = p.find_all(target);
    if sites.len() != 1 || re(r"\bD_A0000000\b").search(header, 0).is_some() {
        return None;
    }
    let (base, address, value) = (grp(target, &sites[0], 1)?.to_vec(), grp(target, &sites[0], 3)?.to_vec(), grp(target, &sites[0], 4)?.to_vec());
    let mut uniq = vec![base, address, value];
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 3 {
        return None;
    }
    let part = view(source, name)?;
    let prefix = slice(&part.clean, 0, part.opening);
    re_m(r"^extern M2C_UNK D_A0000000\s*;").search(prefix, 0)?;
    let sg = re(&format!(r"\b{}\s*\(\s*[su]32\s+({IDENT})\s*,\s*[su]32\s+({IDENT})\s*\)\s*$", e(name))).search(prefix, 0)?;
    let (addr, val) = (grp(prefix, &sg, 1)?.to_vec(), grp(prefix, &sg, 2)?.to_vec());
    let body = part.body();
    let stmt = re_m(&format!(r"^[ \t]*(\*\(\s*{}\s*\|\s*\(s32\)\s*&D_A0000000\s*\))\s*=\s*{}\s*;", st(&addr), st(&val))).search(body, 0)?;
    if st(body).matches("D_A0000000").count() != 1 {
        return None;
    }
    let left = part.opening + 1;
    Some(edit(source, &[(left + stmt[2].unwrap(), left + stmt[3].unwrap(), cs(&format!("*(volatile u32 *)({} | 0xA0000000U)", st(&addr))))]))
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    if asm.is_empty() || !contains(source, "*(") {
        return Ok(vec![]);
    }
    if contains(asm, "sll") && contains(asm, "lw") {
        let text = assembly(asm);
        let lk = cs(&format!(
            "lw ({REG}), ({NUMBER})\\(\\$a0\\)\nlbu ({REG}), {ZERO}\\(\\$a1\\)\nlw ({REG}), ({NUMBER})\\(\\1\\)\nsll \\3, \\3, {SHIFT}\naddu \\3, \\3, \\4\nlw \\3, {ZERO}\\(\\3\\)\naddu \\1, \\1, \\3\naddiu \\$v0, \\$a1, (?:0x1|1)\njr \\$ra\nsw \\1, ({NUMBER})\\(\\$a0\\)"
        ));
        // group numbers: 1 object, 2 object_offset, 3 index, 4 table, 5 table_offset, 6 store_offset
        if let Some(h) = fullmatch(&[&lk], 0, &text) {
            if let Some(candidate) = lookup_adapter(source, name, &text, &h)? {
                return Ok(vec![("initial_typed_index_word".into(), candidate)]);
            }
        }
        let cmp = cs(&format!(
            "lbu ({REG}), {ZERO}\\(\\$a0\\)\nlui ({REG}), %hi\\(({IDENT}) \\+ ({NUMBER})\\)\naddiu \\2, \\2, %lo\\(\\3 \\+ \\4\\)\nlbu ({REG}), {ZERO}\\(\\$a1\\)\nsll \\1, \\1, {SHIFT}\naddu \\1, \\1, \\2\nsll \\5, \\5, {SHIFT}\naddu \\5, \\5, \\2\nlw \\1, {ZERO}\\(\\1\\)\nlw \\5, {ZERO}\\(\\5\\)\njr \\$ra\nsltu \\$v0, \\5, \\1"
        ));
        if let Some(h) = fullmatch(&[&cmp], 0, &text) {
            if let Some(candidate) = comparison(source, name, header, &text, &h)? {
                return Ok(vec![("initial_indexed_word_comparison".into(), candidate)]);
            }
        }
    }
    if contains(source, "D_A0000000") && contains(asm, "%hi(D_A0000000)") {
        if let Some(candidate) = store(source, name, header, &assembly(asm)) {
            return Ok(vec![("initial_mapped_word_store".into(), candidate)]);
        }
    }
    let _ = (blank, find, strip);
    Ok(vec![])
}

fn lookup_adapter(source: &[char], name: &[char], target: &[char], t: &[Option<usize>]) -> R<Option<Text>> {
    // `lookup` reads the target's groups by the numbering above
    lookup(source, name, target, t)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_word_drafts.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
