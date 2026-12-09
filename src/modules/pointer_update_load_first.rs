//! pointer_update_load_first: a compound update through a pointer local, with an unrelated statement between the
//! pointer's assignment and the update, written with the old value read right after the pointer is set:
//!
//! ```text
//! p = &T[i];                   p = &T[i];
//! G = 1;               ->      old = *p;
//! *p -= 1;                     G = 1;
//!                              *p = old - 1;
//! ```
//!
//! The target loads the element before the store in between (`lw` above the `sw` of the global, the decrement after
//! it). Written as `*p -= 1` after the store, GCC 2.8.1 keeps the load where the source has it: a store to a global
//! may alias `*p`, so neither cse nor the scheduler lifts the load above it. A 2011-instruction N64 player update (SN
//! GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 480 -> 350 with it (its weapon-count decrement after a flag store).
//! The new local takes the pointer's pointee type (`s32` when the pointer's declaration is not a plain `T *p;`).
//! A pointer local that is assigned elsewhere too is first offered with a pointer of its own (`own_ptr`): the
//! measured step needed both (425 with the shared pointer). Offered for each update with one to four statements between, none of which mentions the pointer or the new local.
//! Also stages a word-sized bit update before publishing the pointer, with the write back after publication.
//! The integer pointee and the pointer-valued destination are distinct under C's effective-type rules.
use super::integer_repair_support::{view, View};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "pointer_update_load_first";
const LOCAL: &str = "old_value";
const OWN: &str = "own_ptr";
const LOOKBACK: usize = 4;
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 181,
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

/// `*p OP= e;`: (p, OP, e).
fn update(line: &str) -> Option<(&str, &str, &str)> {
    let t = line.trim().strip_prefix('*')?.strip_suffix(';')?;
    for op in ["+", "-", "|", "&", "^"] {
        if let Some((p, e)) = t.split_once(&format!(" {op}= ")) {
            if is_ident(p) {
                return Some((p, op, e));
            }
        }
    }
    None
}

fn publication_variant(part: &View, lines: &[&str], clean: &[&str]) -> Option<Vec<char>> {
    let mut last = clean.iter().rposition(|line| !line.trim().is_empty())?;
    // The shared function span may include the newline after the closing brace.
    if clean[last].trim() == "}" {
        last = clean[..last].iter().rposition(|line| !line.trim().is_empty())?;
    }
    let update_index = last.checked_sub(1)?;
    let (pointer, op, mask) = update(clean[update_index])?;
    let (global, published) = clean[last].trim().strip_suffix(';')?.split_once(" = ")?;
    if published != pointer || !is_ident(global) || global == pointer || !matches!(op, "|" | "&" | "^") {
        return None;
    }
    let digits = mask.strip_prefix("0x").or_else(|| mask.strip_prefix("0X"));
    if !digits.map_or_else(
        || !mask.is_empty() && mask.bytes().all(|b| b.is_ascii_digit()),
        |hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()),
    ) {
        return None;
    }
    // A preceding standalone assignment makes the update a separate statement even in unbraced source.
    let assignment = clean.get(update_index.checked_sub(1)?)?.trim();
    if !assignment.starts_with(&format!("{pointer} = "))
        || !assignment.ends_with(';')
        || assignment[..assignment.len() - 1].contains([';', '{', '}'])
        || (update_index..=last).any(|i| lines[i] != clean[i])
    {
        return None;
    }

    // Require an actual word pointer local and a visible, unqualified pointer declaration for the destination.
    let declaration = clean.iter().position(|line| !line.trim().is_empty())?;
    let pointee = clean[declaration].trim().strip_suffix(&format!(" *{pointer};"))?;
    if !matches!(pointee, "s32" | "u32" | "int" | "unsigned int") {
        return None;
    }
    let prior_source: String = part.clean[..part.opening].iter().collect();
    let external = format!("extern {pointee} *{global};");
    let (prior_declarations, signature) = prior_source.split_at(prior_source.rfind(';')? + 1);
    if mentions(signature, global)
        || !prior_declarations.split('\n').map(str::trim).any(|line| line == external)
    {
        return None;
    }
    // Accept earlier reads in null guards and as a sole argument. Other uses could declare a shadowing local.
    if clean[..update_index].iter().any(|line| {
        let line = line.trim();
        mentions(line, global)
            && line != format!("if ({global} != NULL)")
            && !line.strip_suffix(&format!("({global});")).is_some_and(is_ident)
    }) {
        return None;
    }
    let all_clean: String = part.clean.iter().collect();
    if mentions(&all_clean, "volatile") || mentions(&all_clean, "may_alias") || mentions(&all_clean, LOCAL) {
        return None;
    }

    let decl_indent = &lines[declaration][..lines[declaration].len() - lines[declaration].trim_start().len()];
    let indent = &lines[update_index][..lines[update_index].len() - lines[update_index].trim_start().len()];
    let mut out = Vec::new();
    out.extend(lines[..=declaration].iter().map(|line| line.to_string()));
    out.push(format!("{decl_indent}{pointee} {LOCAL};"));
    out.extend(lines[declaration + 1..update_index].iter().map(|line| line.to_string()));
    out.push(format!("{indent}{LOCAL} = *{pointer};"));
    out.push(lines[last].to_string());
    out.push(format!("{indent}{LOCAL} {op}= {mask};"));
    out.push(format!("{indent}*{pointer} = {LOCAL};"));
    out.extend(lines[last + 1..].iter().map(|line| line.to_string()));
    let mut child = part.source[..part.opening + 1].to_vec();
    child.extend(out.join("\n").chars());
    child.extend(&part.source[part.end - 1..]);
    Some(child)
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
    let mut output = publication_variant(&part, &lines, &clean)
        .into_iter()
        .map(|child| (cs(FAMILY), child))
        .collect::<Vec<_>>();
    for (u, line) in clean.iter().enumerate() {
        let Some((p, op, e)) = update(line) else { continue };
        if lines[u].trim() != line.trim() || mentions(e, p) {
            continue;
        }
        let assign = format!("{p} = ");
        let Some(a) = (u.saturating_sub(LOOKBACK + 1)..u).rev().find(|&k| clean[k].trim().starts_with(&assign)) else { continue };
        let between: Vec<usize> = (a + 1..u).filter(|&k| !clean[k].trim().is_empty()).collect();
        if between.is_empty()
            || between.iter().any(|&k| {
                let t = clean[k].trim();
                mentions(t, p) || t.contains('{') || t.contains('}') || !t.ends_with(';') || t.starts_with("goto ") || t.starts_with("return")
            })
        {
            continue;
        }
        // the pointee type from `T *p;`
        let pointee = clean
            .iter()
            .filter_map(|l| l.trim().strip_suffix(&format!(" *{p};")).map(str::trim))
            .find(|t| t.split_whitespace().all(is_ident))
            .unwrap_or("s32")
            .to_string();
        // a pointer local assigned elsewhere too gets one of its own first: its other live range shares its register
        let shared = clean.iter().enumerate().any(|(k, l)| k != a && l.trim().starts_with(&assign));
        let mut names = vec![p.to_string()];
        if shared && !mentions(&body, OWN) {
            names.insert(0, OWN.to_string());
        }
        for q in names {
            let mut out: Vec<String> = Vec::new();
            for (k, l) in lines.iter().enumerate() {
                if k == 1 {
                    out.push(format!("    {pointee} {LOCAL};"));
                    if q != p {
                        out.push(format!("    {pointee} *{q};"));
                    }
                }
                let indent: String = l.chars().take_while(|c| c.is_whitespace()).collect();
                if k == u {
                    out.push(format!("{indent}*{q} = {LOCAL} {op} {e};"));
                    continue;
                }
                if k == a {
                    out.push(l.replacen(&assign, &format!("{q} = "), 1));
                    out.push(format!("{indent}{LOCAL} = *{q};"));
                    continue;
                }
                out.push(l.to_string());
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(out.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
        if output.len() >= LIMIT {
            break;
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_update_load_first.variants" if args.len() == 2 => {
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

    #[test]
    fn reads_the_old_value_before_the_store_in_between() {
        let src = "void f(s32 i) {\n    s16 *p;\n    if (S[i] != 0xD) {\n        p = &C[i];\n        G = 1;\n        *p -= 1;\n    }\n}\n";
        let t = texts(src);
        assert_eq!(t, vec!["void f(s32 i) {\n    s16 old_value;\n    s16 *p;\n    if (S[i] != 0xD) {\n        p = &C[i];\n        old_value = *p;\n        G = 1;\n        *p = old_value - 1;\n    }\n}\n".to_string()]);
    }

    #[test]
    fn declines_adjacent_updates_and_statements_using_the_pointer() {
        assert!(texts("void f(s32 i) {\n    s32 *p;\n    p = &C[i];\n    *p += 1;\n}\n").is_empty());
    }

    #[test]
    fn gives_a_shared_pointer_its_own_first() {
        let src = "void f(s32 i) {\n    s32 *p;\n    p = &D[i];\n    *p += 1;\n    p = &C[i];\n    G = 1;\n    *p -= 1;\n}\n";
        let t = texts(src);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    s32 old_value;\n    s32 *own_ptr;\n"), "{}", t[0]);
        assert!(t[0].contains("    own_ptr = &C[i];\n    old_value = *own_ptr;\n    G = 1;\n    *own_ptr = old_value - 1;\n"), "{}", t[0]);
        assert!(t[1].contains("    p = &C[i];\n    old_value = *p;\n"), "{}", t[1]);
        assert!(texts("void f(s32 i) {\n    s32 *p;\n    p = &C[i];\n    G = *p;\n    *p += 1;\n}\n").is_empty());
    }

    #[test]
    fn stages_word_update_around_pointer_publication() {
        let src = "extern s32 *G;\nvoid f(void) {\n  s32 *p;\n  if (G != NULL)\n    close(G);\n  p = acquire();\n  *p |= 6;\n  G = p;\n}\n";
        let want = "extern s32 *G;\nvoid f(void) {\n  s32 *p;\n  s32 old_value;\n  if (G != NULL)\n    close(G);\n  p = acquire();\n  old_value = *p;\n  G = p;\n  old_value |= 6;\n  *p = old_value;\n}\n";
        assert_eq!(texts(src), vec![want]);
    }

    #[test]
    fn declines_aliasing_qualified_and_effectful_publications() {
        let src = "extern s32 *G;\nvoid f(void) {\n  s32 *p;\n  p = acquire();\n  *p |= 6;\n  G = p;\n}\n";
        for (from, to) in [
            ("s32", "unsigned char"),
            ("extern s32 *G", "extern s32 *volatile G"),
            ("extern s32 *G;\n", ""),
            ("p = acquire();", "s32 *G;\n  p = acquire();"),
            ("p = acquire();", "p = acquire();\n  if (done())"),
            ("|= 6", "|= get_mask()"),
        ] {
            assert!(texts(&src.replace(from, to)).is_empty(), "{from} -> {to}");
        }
    }
}
