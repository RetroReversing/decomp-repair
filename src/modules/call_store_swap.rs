//! call_store_swap.py: a store written after a call that the target does before it. Complete.
use super::integer_repair_support::{view, View};
use super::line_scan::{apply, lines};
use super::pattern_repairs::re;
use super::wave3_m_util::grp;
use super::mirror_local_drop::{unseen_local, unseen_value};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "call_store_swap";
const LIMIT: usize = 8;
const TYPES: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "void", "char", "short", "int", "long",
    "unsigned", "signed", "float", "double", "volatile", "const", "struct", "union", "M2C_FIELD"];

fn is_type(t: &[char]) -> bool {
    TYPES.iter().any(|k| t == &cs(k)[..])
}

fn calls(text: &[char]) -> Vec<Text> {
    re(r"([A-Za-z_]\w*)\s*\(").find_all(text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).filter(|n| !is_type(n)).collect()
}

/// `variants(source, name)`.
pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "call_store_swap",
    families: &["call_store_swap"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Whether `store` writes a local nothing can see, from such values, and the call's line does not name it: then the call
/// cannot tell which came first.
fn unseen_store(part: &View, call: &[char], store: &[char]) -> bool {
    let target = re(r"([A-Za-z_]\w*)\s*(?:\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\]|\.\s*\w+)\s*=(?!=)");
    let Some(m) = target.match_at(store, 0) else { return false };
    let Some(local) = grp(store, &m, 1) else { return false };
    let named: String = local.iter().collect();
    re(&format!(r"(?<![\w.>]){named}\b")).search(call, 0).is_none() && unseen_local(part, local) && unseen_value(part, &store[m[1].unwrap()..])
}

/// How the listing spells the store `line` makes: `0x14($` for a member, `%lo(SYM` or `SYM@` for a symbol.
fn stored_as(line: &[char]) -> Option<Vec<String>> {
    let line: String = line.iter().collect();
    let line: Vec<char> = line.chars().collect();
    // m2c's own member names and `*(T *)(base + 0x14)` say their offset
    if let Some(m) = re(r"(?:\*.*\+\s*(0x[0-9A-Fa-f]+|\d+)\)|[A-Za-z_]\w*->unk([0-9A-Fa-f]+))\s*=(?!=)").match_at(&line, 0) {
        let offset = match grp(&line, &m, 1) {
            Some(n) => n.iter().collect::<String>(),
            None => format!("0x{}", grp(&line, &m, 2)?.iter().collect::<String>()),
        };
        return Some(vec![format!("{offset}($"), format!("{offset}(r")]);
    }
    let m = re(r"([A-Za-z_]\w*)\s*(?:\[[^\]]*\]|\.\s*\w+)*\s*=(?!=)").match_at(&line, 0)?;
    let symbol: String = grp(&line, &m, 1)?.iter().collect();
    Some(vec![format!("%lo({symbol}"), format!("{symbol}@")])
}

/// Whether the listing makes that store between the call before some call of `callee` and it, its delay slot included.
fn stored_before(asm: &[char], callee: &[char], spelled: &[String]) -> bool {
    let listing: String = asm.iter().collect();
    let callee: String = callee.iter().collect();
    let lines: Vec<String> = listing.lines().filter_map(super::call_arity_from_registers::instruction).collect();
    let mut from = 0;
    for (k, line) in lines.iter().enumerate() {
        if !["jal", "bl"].contains(&line.split_whitespace().next().unwrap_or("")) {
            continue;
        }
        let segment = &lines[from..lines.len().min(k + 2)];
        from = k + 2;
        if line.split_whitespace().nth(1) == Some(&callee) && segment.iter().any(|l| l.starts_with('s') && spelled.iter().any(|n| l.contains(n.as_str()))) {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let call = re(r"(?:([A-Za-z_]\w*)\s*\(.*\)\s*;)\Z");
    let store = re(r"(?:(?:\*\s*\(.*\)|[A-Za-z_]\w*(?:\s*\[[^\]]*\]|\s*->\s*\w+|\s*\.\s*\w+)+)\s*=(?!=)[^;]*;)\Z");
    let mut callee: Vec<(Text, Vec<usize>)> = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(m) = call.match_at(line.stripped(), 0) else { continue };
        let c = grp(line.stripped(), &m, 1).unwrap().to_vec();
        let skip = ["if", "while", "for", "switch", "return"].iter().any(|k| c == cs(k));
        if !is_type(&c) && !skip {
            match callee.iter_mut().find(|(k, _)| *k == c) {
                Some(e) => e.1.push(index),
                None => callee.push((c, vec![index])),
            }
        }
    }
    let mut found = vec![];
    for (_, sites) in &callee {
        if sites.len() < 2 {
            continue;
        }
        for &index in sites {
            if index + 1 >= body.len() {
                continue;
            }
            let (first, second) = (&body[index], &body[index + 1]);
            if first.indent() != second.indent() || store.match_at(second.stripped(), 0).is_none() || !calls(second.stripped()).is_empty() {
                continue;
            }
            let target = call.match_at(first.stripped(), 0).and_then(|m| grp(first.stripped(), &m, 1).map(|c| c.to_vec())).unwrap_or_default();
            if !unseen_store(&part, first.stripped(), second.stripped())
                && !stored_as(second.stripped()).is_some_and(|spelled| stored_before(asm, &target, &spelled))
            {
                continue;
            }
            found.push((index, first, second));
        }
    }
    found.sort_by_key(|f| f.0);
    let mut out: Vec<Text> = vec![];
    for (_, first, second) in found {
        let mut rep = second.source.clone();
        rep.push('\n');
        rep.extend_from_slice(&first.source);
        rep.push('\n');
        let child = apply(source, &[(first.start, second.end, rep)]);
        if child != source && !out.contains(&child) {
            out.push(child);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_store_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] });
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_goes_above_the_call_only_where_the_listing_has_it_there() {
        let src = cs("void f(void) {\n    g();\n    D_1[0] = 1;\n    g();\n}\n");
        assert_eq!(variants(&src, &cs("f"), &cs("sw $t0, %lo(D_1)($at)\njal g\nnop\n")).len(), 1);
        assert!(variants(&src, &cs("f"), &cs("jal g\nnop\nsw $t0, %lo(D_1)($at)\n")).is_empty());
    }
    #[test]
    fn a_local_nothing_points_at_is_stored_before_the_call() {
        let made = |line: &str, more: &str| {
            variants(&cs(&format!("void f(s32 a) {{\n    s32 sp4C[2];\n\n    g();\n    {line}\n    g();\n    h({more});\n}}\n")), &cs("f"), &[]).len()
        };
        assert_eq!(made("sp4C[0] = a + 1;", "sp4C[0]"), 1);
        assert_eq!(made("sp4C[0] = D_1;", "sp4C[0]"), 0);
        assert_eq!(made("sp4C[0] = 1;", "sp4C"), 0);
        assert_eq!(made("sp4C[0] = *p;", "0"), 0);
    }
}
