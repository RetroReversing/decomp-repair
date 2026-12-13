//! Rust-only repair: a global array the target indexes through its whole address, rebuilt in a scratch register each
//! time (`lui $t2, %hi(T); addiu $t2, $t2, %lo(T); addu $v0, $v0, $t2`), read through a pointer local set to it once.
//!
//! ```text
//! extern u8 D_flags[];                     extern u8 D_flags[];
//! void f(...) {                            void f(...) {
//!     ...                              ->      u8 *remat_D_flags = D_flags;
//!     if (D_flags[i] == 0) ...                 ...
//!     D_flags[i] = 1;                          if (remat_D_flags[i] == 0) ...
//!                                              remat_D_flags[i] = 1;
//! ```
//!
//! Why: in a function too large for its registers, a pointer local set once to a symbol has a REG_EQUIV note, so when
//! global.c leaves it on the stack, reload rematerialises the symbol's address (`la`) into its reload register at every
//! use and indexes it with `addu`. The array written by name instead gives cc1's own form, `lui $at, %hi(T);
//! addu $at, $at, $i; lbu $v0, %lo(T)($at)`, so every access is one instruction short and uses `$at`. On a
//! 4518-instruction N64 primitive renderer (SN GCC 2.7.2 build 0001, `-G0 -mips3 -O2`), whose light and environment
//! tables are spilled pointer locals, a pointer local for the per-vertex flag table took the score from 105158 to
//! 90198 and one for the light table from 90198 to 89120; the target forms each address in `$t2`/`$t7`, the function's
//! two reload registers.
//!
//! `held_symbol_pointer` covers the same pointer when it lives in a saved register (`$sN`, formed before the first
//! call); this family is its spilled form: the address formed in any other register, twice or more, each time followed
//! by an `addu` that indexes it. Sites: each such symbol declared `extern T sym[...]` and indexed in the function. One
//! child per symbol (at most `LIMIT`), then one with all of them.
use super::csource::{blank, find, sub};
use super::{cs, rx, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "remat_symbol_pointer",
    families: &["remat_symbol_pointer"],
    needs: &["source", "name", "asm"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "remat_symbol_pointer";
const LIMIT: usize = 6;
/// How many times the target must rebuild the address: one `la` is any address computation, two is reload's habit.
const MIN_SITES: usize = 2;
const NOT_TYPES: &[&str] = &["return", "extern", "typedef", "else", "goto", "case", "volatile", "static", "const"];
type S = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The register operands of one assembly line (`$t2`, `$v0`, ...), in order.
fn registers(line: &str) -> Vec<String> {
    let mut out = vec![];
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            let j = i + 1 + line[i + 1..].bytes().take_while(|c| c.is_ascii_alphanumeric()).count();
            out.push(line[i + 1..j].to_string());
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// The text inside `%hi(..)` / `%lo(..)` of a line.
fn reloc(line: &str, kind: &str) -> Option<String> {
    let at = line.find(kind)? + kind.len();
    let rest = &line[at..];
    let end = rest.find(')')?;
    let sym = rest[..end].trim();
    (!sym.is_empty() && sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| sym.to_string())
}

/// `{symbol: sites}`: each symbol whose whole address the target builds in a register other than `$at` and the saved
/// registers (`lui R, %hi(sym)` then `addiu R, R, %lo(sym)`) and then indexes with an `addu` that reads R.
fn rematerialised(asm: &str) -> Vec<(String, usize)> {
    let lines: Vec<&str> = asm.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut counts: Vec<(String, usize)> = vec![];
    for (i, line) in lines.iter().enumerate() {
        if !line.starts_with("lui") {
            continue;
        }
        let Some(sym) = reloc(line, "%hi(") else { continue };
        let regs = registers(line);
        let Some(r) = regs.first() else { continue };
        if r == "at" || r == "gp" || r == "sp" || (r.starts_with('s') && r != "sp") || r == "fp" {
            continue;
        }
        // the matching addiu within the next few lines, then an addu reading R before R is written again
        let Some(k) = (i + 1..(i + 6).min(lines.len())).find(|&k| {
            lines[k].starts_with("addiu") && reloc(lines[k], "%lo(").as_deref() == Some(sym.as_str()) && {
                let rr = registers(lines[k]);
                rr.len() >= 2 && rr[0] == *r && rr[1] == *r
            }
        }) else {
            continue;
        };
        let indexed = lines[k + 1..(k + 8).min(lines.len())].iter().map_while(|l| {
            let rr = registers(l);
            // stop once R is written by anything but the addu we look for
            if rr.first() == Some(r) && !l.starts_with("addu ") {
                return None;
            }
            Some(l.starts_with("addu ") && rr.len() == 3 && (rr[1] == *r || rr[2] == *r))
        });
        if !indexed.into_iter().any(|x| x) {
            continue;
        }
        match counts.iter_mut().find(|c| c.0 == sym) {
            Some(c) => c.1 += 1,
            None => counts.push((sym, 1)),
        }
    }
    counts.retain(|c| c.1 >= MIN_SITES);
    counts
}

/// The element type of `extern T sym[...];`, when `sym` is declared as an array.
fn array_type(clean: &[char], symbol: &[char]) -> Option<S> {
    let re = rx(&[&cs(r"\bextern\s+((?:struct\s+|unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s+"), symbol, &cs(r"\s*\[[^\]\[;]*\]\s*;")], 0);
    let m = re.search(clean, 0)?;
    let ty: S = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
    if NOT_TYPES.iter().any(|t| ty.iter().copied().eq(t.chars())) {
        return None;
    }
    Some(ty)
}

/// Is the symbol indexed (`sym[`) anywhere in the body?
fn indexed(body: &[char], symbol: &[char]) -> Option<usize> {
    let re = rx(&[&cs(r"(?<![\w.>&])"), symbol, &cs(r"\s*\[")], 0);
    re.search(body, 0).map(|m| m[0].unwrap())
}

fn build(source: &[char], opening: usize, end: usize, picked: &[&(S, S)]) -> S {
    let mut body = source[opening + 1..end].to_vec();
    let mut decls: S = vec![];
    for (symbol, ty) in picked {
        let mut local = cs("remat_");
        local.extend_from_slice(symbol);
        let re = rx(&[&cs(r"(?<![\w.>&])"), symbol, &cs(r"\b(?=\s*\[)")], 0);
        body = sub(&re, &body, &local);
        decls.extend(cs("\n    "));
        decls.extend_from_slice(ty);
        decls.extend(cs(" *"));
        decls.extend_from_slice(&local);
        decls.extend(cs(" = "));
        decls.extend_from_slice(symbol);
        decls.push(';');
    }
    let mut out = source[..opening + 1].to_vec();
    out.extend(decls);
    out.extend(body);
    out.extend_from_slice(&source[end..]);
    out
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    let body: S = clean[opening + 1..hi_c.max(opening + 1)].to_vec();
    let mut found: Vec<(usize, S, S)> = vec![];
    for (symbol, _) in rematerialised(&st(asm)) {
        let symbol = cs(&symbol);
        let Some(ty) = array_type(&clean, &symbol) else { continue };
        let mut local = cs("remat_");
        local.extend_from_slice(&symbol);
        if clean.windows(local.len()).any(|w| w == &local[..]) {
            continue;
        }
        if let Some(first) = indexed(&body, &symbol) {
            found.push((first, symbol, ty));
        }
    }
    found.sort();
    let picked: Vec<(S, S)> = found.into_iter().take(LIMIT).map(|i| (i.1, i.2)).collect();
    let mut out: Vec<(S, S)> = picked.iter().map(|i| (cs(FAMILY), build(source, opening, hi, &[i]))).collect();
    if picked.len() > 1 {
        out.push((cs(FAMILY), build(source, opening, hi, &picked.iter().collect::<Vec<_>>())));
    }
    out.into_iter().filter(|i| i.1 != source).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "remat_symbol_pointer.variants" => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    const SRC: &str = "extern u8 D_flags[];\nextern Lit D_lit[];\nextern s32 D_count;\nvoid f(s16 *idx) {\n    if (D_flags[idx[0]] == 0) {\n        D_lit[idx[0]].r = 1;\n        D_flags[idx[0]] = 1;\n    }\n    D_count++;\n}\n";

    /// Two rebuilt addresses of each table, as reload writes them in `$t2`/`$t7`.
    const ASM: &str = "lh $v0, ($t2)\nlui $t2, %hi(D_flags)\naddiu $t2, $t2, %lo(D_flags)\naddu $v0, $t2, $v0\nlbu $v0, ($v0)\n\
lui $t7, %hi(D_lit)\naddiu $t7, $t7, %lo(D_lit)\nsll $v0, $v0, 3\naddu $v0, $v0, $t7\nsh $v1, ($v0)\n\
lui $t2, %hi(D_flags)\naddiu $t2, $t2, %lo(D_flags)\naddu $v0, $t2, $v0\nsb $t7, ($v0)\n\
lui $t7, %hi(D_lit)\naddiu $t7, $t7, %lo(D_lit)\naddu $v0, $a0, $t7\nlh $v1, ($v0)\n";

    #[test]
    fn holds_each_rebuilt_table_in_a_pointer_local() {
        let k = kids(SRC, ASM);
        assert_eq!(k.len(), 3, "{k:#?}");
        let want = "extern u8 D_flags[];\nextern Lit D_lit[];\nextern s32 D_count;\nvoid f(s16 *idx) {\n    u8 *remat_D_flags = D_flags;\n    if (remat_D_flags[idx[0]] == 0) {\n        D_lit[idx[0]].r = 1;\n        remat_D_flags[idx[0]] = 1;\n    }\n    D_count++;\n}\n";
        assert_eq!(k[0], want, "{k:#?}");
        assert!(k[1].contains("    Lit *remat_D_lit = D_lit;\n") && k[1].contains("remat_D_lit[idx[0]].r = 1;"), "{k:#?}");
        assert!(k[2].contains("remat_D_flags[idx[0]] = 1;") && k[2].contains("remat_D_lit[idx[0]].r"), "{k:#?}");
    }

    #[test]
    fn declines_one_address_saved_registers_and_at() {
        // one `la` is an ordinary address computation, not reload's
        let once: String = ASM.lines().take(10).map(|l| format!("{l}\n")).collect();
        assert!(kids(SRC, &once).iter().all(|t| !t.contains("remat_D_flags")), "{:#?}", kids(SRC, &once));
        // a saved register is held_symbol_pointer's, `$at` is cc1's own symbol access
        let saved = ASM.replace("$t2", "$s3");
        assert!(kids(SRC, &saved).iter().all(|t| !t.contains("remat_D_flags")), "{:#?}", kids(SRC, &saved));
        let at = ASM.replace("$t2", "$at");
        assert!(kids(SRC, &at).iter().all(|t| !t.contains("remat_D_flags")), "{:#?}", kids(SRC, &at));
    }

    #[test]
    fn declines_an_address_not_indexed_and_a_scalar() {
        // the address formed but not indexed by an addu (passed on whole)
        let whole = ASM.replace("addu $v0, $t2, $v0\n", "move $a0, $t2\n");
        assert!(kids(SRC, &whole).iter().all(|t| !t.contains("remat_D_flags")), "{:#?}", kids(SRC, &whole));
        // a scalar global: no element type to point at
        let scalar = ASM.replace("D_flags", "D_count");
        assert!(kids(SRC, &scalar).iter().all(|t| !t.contains("remat_D_count")), "{:#?}", kids(SRC, &scalar));
        // a function that already holds it
        let held = SRC.replace("void f(s16 *idx) {\n", "void f(s16 *idx) {\n    u8 *remat_D_flags = D_flags;\n");
        assert!(kids(&held, ASM).iter().all(|t| !t.contains("remat_D_flags = D_flags;\n    u8 *remat_D_flags")));
    }
}
