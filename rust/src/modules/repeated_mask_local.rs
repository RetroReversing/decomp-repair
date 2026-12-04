//! repeated_mask_local: one masked value read by a chain of tests and a store, held in a local set just before the
//! chain:
//!
//! ```text
//! if (((s32) ((u8) (v & 0xFF))) == 4) {        kind = v & 0xFF;
//!     ...                                      if (kind == 4) {
//! } else if (((s32) ((u8) (v & 0xFF))) == 5) {     ...
//!     p->k = ((s32) ((u8) (v & 0xFF)));   ->   } else if (kind == 5) {
//! }                                                p->k = kind;
//!                                              }
//! ```
//!
//! m2c writes the byte of a wider variable again at each use. The target computes it once (`andi $v1, $fp, 0xff`)
//! into a register the whole chain and the store read; as separate expressions each use is its own `andi`, which
//! GCC 2.8.1's cse merges only inside one extended basic block, and the store's copy lands elsewhere. A 2011-instruction
//! N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 165 -> 115 with `s32 kind = var_fp & 0xFF;`
//! before its weapon-kind chain. Offered for each variable whose `& 0xFF`/`& 0xFFFF` is read at least three times
//! within forty lines with the variable unchanged, as an `s32` local and as the mask's unsigned type. Proposals; the
//! byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "repeated_mask_local";
const LOCAL: &str = "masked_value";
const WINDOW: usize = 40;
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 183,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn mentions(s: &str, w: &str) -> bool {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w).any(|(k, _)| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
}

/// The spellings of `v`'s masked value m2c writes, longest first.
fn spellings(v: &str, mask: &str) -> Vec<String> {
    let narrow = if mask == "0xFF" { "u8" } else { "u16" };
    vec![
        format!("((s32) (({narrow}) ({v} & {mask})))"),
        format!("(({narrow}) ({v} & {mask}))"),
        format!("({v} & {mask})"),
    ]
}

/// Does line `l` assign `v`?
fn assigns(l: &str, v: &str) -> bool {
    let t = l.trim();
    let b = t.as_bytes();
    t.match_indices(v).any(|(k, _)| {
        let before_ok = k == 0 || !(b[k - 1].is_ascii_alphanumeric() || b[k - 1] == b'_');
        let rest = t[k + v.len()..].trim_start();
        before_ok
            && (rest.starts_with("++")
                || rest.starts_with("--")
                || (rest.starts_with('=') && !rest.starts_with("=="))
                || (rest.len() > 1 && rest[1..].starts_with('=') && "+-*/|&^<>".contains(&rest[..1])))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || mentions(&body, LOCAL) {
        return vec![];
    }
    let mut output = Vec::new();
    let mut taken: Vec<(String, usize)> = Vec::new();
    for (first, line) in clean.iter().enumerate() {
        let t = line.trim();
        // the chain starts at a plain statement: an `if (` line (not `} else if`) or an assignment
        if !(t.starts_with("if (") || (t.ends_with(';') && t.contains(" = "))) || lines[first] != *line {
            continue;
        }
        for mask in ["0xFF", "0xFFFF"] {
            // each `(v & mask)` on this line names a candidate
            let mut at = 0;
            while let Some(k) = t[at..].find(&format!(" & {mask})")) {
                let end = at + k;
                at = end + 3;
                let start = t[..end].rfind('(').map(|s| s + 1).unwrap_or(0);
                let v = &t[start..end];
                if !is_ident(v) || assigns(t, v) || taken.iter().any(|(tv, until)| tv == v && first <= *until) {
                    continue;
                }
                let forms = spellings(v, mask);
                let mut uses: Vec<usize> = Vec::new();
                let mut count = 0;
                for k in first..(first + WINDOW).min(clean.len()) {
                    if k > first && assigns(clean[k], v) {
                        break;
                    }
                    let n: usize = forms.iter().fold((clean[k].to_string(), 0), |(s, n), f| (s.replace(f.as_str(), "#"), n + s.matches(f.as_str()).count())).1;
                    if n > 0 {
                        uses.push(k);
                        count += n;
                    }
                }
                if count < 3 {
                    continue;
                }
                let last = *uses.last().unwrap();
                taken.push((v.to_string(), last));
                let unsigned = if mask == "0xFF" { "u8" } else { "u16" };
                for ty in ["s32", unsigned] {
                    let mut out: Vec<String> = Vec::new();
                    for (k, l) in lines.iter().enumerate() {
                        if k == 1 {
                            out.push(format!("    {ty} {LOCAL};"));
                        }
                        if k == first {
                            let indent: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                            out.push(format!("{indent}{LOCAL} = {v} & {mask};"));
                        }
                        if uses.contains(&k) {
                            let mut s = l.to_string();
                            for f in &forms {
                                s = s.replace(f.as_str(), LOCAL);
                            }
                            out.push(s);
                        } else {
                            out.push(l.to_string());
                        }
                    }
                    let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                    child.extend(out.join("\n").chars());
                    child.extend(source[part.end - 1..].iter());
                    output.push((cs(FAMILY), child));
                }
            }
        }
        if output.len() >= LIMIT {
            break;
        }
    }
    output.truncate(LIMIT);
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_mask_local.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    const SOURCE: &str = "void f(S *p, s32 v) {\n    if (!(((s32) ((u8) (v & 0xFF))) != 4)) {\n        g();\n    } else if (((s32) ((u8) (v & 0xFF))) == 5) {\n        p->k = ((s32) ((u8) (v & 0xFF)));\n    }\n}\n";

    #[test]
    fn holds_the_masked_value_in_one_local() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert_eq!(t[0], "void f(S *p, s32 v) {\n    s32 masked_value;\n    masked_value = v & 0xFF;\n    if (!(masked_value != 4)) {\n        g();\n    } else if (masked_value == 5) {\n        p->k = masked_value;\n    }\n}\n");
        assert!(t[1].contains("    u8 masked_value;\n"), "{}", t[1]);
    }

    #[test]
    fn declines_two_uses_or_a_write_between() {
        assert!(texts(&SOURCE.replace("        p->k = ((s32) ((u8) (v & 0xFF)));\n", "        p->k = 1;\n")).is_empty());
        assert!(texts(&SOURCE.replace("        g();\n", "        v = 3;\n")).is_empty());
    }
}
