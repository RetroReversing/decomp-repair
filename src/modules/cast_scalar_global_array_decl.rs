//! Rewrite cast-indexed scalar global declarations into typed array declarations.
//!
//! Two shapes: `((s16 *)D_80085658)[i]`, and (when there is none of those) an element type cast off the global's address,
//! `((struct { u8 p[0x35]; u8 b; u8 r[2]; } *)&gTable)[i].b` with `extern u8 gTable;`. The read of a declared record array
//! is an ARRAY_REF of the symbol, and an SN64 GCC 2.7.2 function then builds the table's address before the index's
//! (20 -> 0); the cast through a declared `u8` array leaves the two `lui` rows swapped.
use super::renderer_loop_shapes::{apply, close, fresh, function, identifier, is_ident, occurrences, skip_ws, token_end, TYPES};

use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cast_scalar_global_array_decl",
    families: &["cast_scalar_global_array_decl"],
    needs: &["source", "name"],
    order: 156,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let rx = re(r"\(\(([A-Za-z0-9_]+)\s*\*\)(D_[0-9A-Fa-f]{8})\)\[([^\]]+)\]");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let elem_ty: String = group(source, &m, 1).iter().collect();
        let sym: String = group(source, &m, 2).iter().collect();
        let decl_rx = re_m(&format!(r"^extern\s+[A-Za-z0-9_]+\s+{sym};"));
        let decls = finditer(&decl_rx, source, 0, source.len());
        let Some(dm) = decls.first() else {
            continue;
        };
        let (ds, de) = (dm[0].unwrap(), dm[1].unwrap());
        let mut next: String = source[..ds].iter().collect();
        next.push_str(&format!("extern {elem_ty} {sym}[];"));
        next.push_str(&source[de..].iter().collect::<String>());
        let needle = format!("(({elem_ty} *){sym})[");
        let needle_nospace = format!("(({elem_ty}*){sym})[");
        let repl = format!("{sym}[");
        next = next.replace(&needle, &repl).replace(&needle_nospace, &repl);
        if next != src {
            out.push((cs("cast_scalar_global_array_decl"), cs(&next)));
            break;
        }
    }
    if out.is_empty() {
        out.extend(address_casts(source, name));
    }
    out
}

/// One child per global read only as `((TYPE *)&global)[..]`: the global declared as an array of TYPE, an anonymous struct
/// named above it. None when any other mention of the global exists: it would read the new declaration.
fn address_casts(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(f) = function(source, name) else { return vec![] };
    let (b, clean) = (f.clean.as_bytes(), &f.clean);
    let mut out = vec![];
    let mut done: Vec<&str> = vec![];
    for amp in (f.open..f.end).filter(|&i| b[i] == b'&' && b[i - 1] != b'&' && b[i + 1] != b'&') {
        let at = skip_ws(b, amp + 1);
        let symbol = &clean[at..token_end(b, at)];
        if !identifier(symbol) || done.contains(&symbol) {
            continue;
        }
        done.push(symbol);
        if let Some(child) = declared_array(&f.text, clean, symbol) {
            out.push((cs("cast_scalar_global_array_decl"), cs(&child)));
        }
    }
    out
}

fn declared_array(text: &str, clean: &str, symbol: &str) -> Option<String> {
    let b = clean.as_bytes();
    let mut extern_line: Option<(usize, usize)> = None;
    let mut element: Option<String> = None;
    let mut edits = vec![];
    for at in occurrences(b, 0, b.len(), symbol) {
        let end = at + symbol.len();
        let line = clean[..at].rfind(['\n', ';', '}']).map_or(0, |p| p + 1);
        if let Some(rest) = clean[line..at].trim_start().strip_prefix("extern ") {
            let after = skip_ws(b, end);
            let bounds = if b.get(after) == Some(&b'[') { close(b, after)? } else { after };
            // one plain scalar or array, `extern u8 gTable;`
            if extern_line.is_some() || !identifier(rest.trim()) || b.get(skip_ws(b, bounds)) != Some(&b';') {
                return None;
            }
            let first = line + clean[line..].find("extern")?;
            extern_line = Some((first, skip_ws(b, bounds) + 1));
            continue;
        }
        // `(` `(TYPE *)` `&` symbol `)` `[`
        let before = clean[..at].trim_end().strip_suffix('&')?.trim_end().strip_suffix(')')?;
        let ty = before.trim_end().strip_suffix('*')?.trim_end();
        let open = opening(b, before.len())?;
        let ty = text[open + 1..ty.len()].split_whitespace().collect::<Vec<_>>().join(" ");
        let outer = clean[..open].trim_end().len().checked_sub(1)?;
        let shut = skip_ws(b, end);
        if b[outer] != b'(' || b.get(shut) != Some(&b')') || b.get(skip_ws(b, shut + 1)) != Some(&b'[') {
            return None;
        }
        // `f((T *)&x)[1]` indexes the call's result
        if clean[..outer].trim_end().bytes().last().is_some_and(is_ident) && !clean[..outer].trim_end().ends_with("return") {
            return None;
        }
        if element.get_or_insert_with(|| ty.clone()) != &ty {
            return None;
        }
        edits.push((outer, shut + 1, symbol.to_string()));
    }
    let ((start, stop), element) = (extern_line?, element?);
    let (record, tag) = if let Some(body) = element.strip_prefix("struct").map(str::trim_start).filter(|t| t.starts_with('{') && t.ends_with('}')) {
        let tag = fresh(text, "TableRecord");
        (format!("typedef struct {body} {tag};\n"), tag)
    } else if identifier(&element) {
        (String::new(), element.clone())
    } else {
        return None;
    };
    // the type must be known where the declaration stands
    let e = element.as_bytes();
    let mut i = 0;
    while i < e.len() {
        let end = token_end(e, i);
        let word = &element[i..end];
        if identifier(word) && !TYPES.contains(&word) {
            let named_later = occurrences(b, stop, b.len(), word).into_iter().any(|p| {
                b.get(skip_ws(b, p + word.len())) == Some(&b';')
                    && (clean[..p].trim_end().ends_with('}') || clean[..p].rsplit([';', '}']).next().is_some_and(|s| s.trim_start().starts_with("typedef")))
            });
            if named_later {
                return None;
            }
        }
        i = end.max(i + 1);
    }
    edits.push((start, stop, format!("{record}extern {tag} {symbol}[];")));
    apply(text, edits)
}

/// The `(` matching the `)` at `at`.
fn opening(b: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0;
    for i in (0..=at).rev() {
        match b[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_scalar_global_array_decl.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_cast_scalar_global_to_array() {
        let src = cs("extern s32 D_80085658;\ns32 f(s32 i) { return ((s16 *)D_80085658)[i]; }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("extern s16 D_80085658[];"));
        assert!(txt.contains("D_80085658[i]"));
    }

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const RECORD: &str = "extern u8 gTable;\nextern s32 gIndex;\n\ns32 f(void) {\n    g(((struct { u8 p[0x35]; u8 b; u8 r[2]; } *)&gTable)[gIndex].b);\n    return ((struct { u8 p[0x35]; u8 b; u8 r[2]; } *) &gTable)[gIndex + 1].b;\n}\n";

    #[test]
    fn a_record_cast_off_a_globals_address_becomes_its_declaration() {
        assert_eq!(run(RECORD), ["typedef struct { u8 p[0x35]; u8 b; u8 r[2]; } TableRecord;\nextern TableRecord gTable[];\nextern s32 gIndex;\n\ns32 f(void) {\n    g(gTable[gIndex].b);\n    return gTable[gIndex + 1].b;\n}\n"]);
        assert_eq!(run("extern u8 gTable[];\ns32 f(s32 i) { return ((s16 *)&gTable)[i]; }\n"), ["extern s16 gTable[];\ns32 f(s32 i) { return gTable[i]; }\n"]);
    }

    #[test]
    fn another_use_of_the_global_or_an_unknown_type_makes_no_child() {
        assert!(run(&RECORD.replace("    return", "    gTable = 1;\n    return")).is_empty());
        assert!(run(&RECORD.replace("    return", "    g(&gTable);\n    return")).is_empty());
        assert!(run(&RECORD.replacen("u8 r[2]", "s8 r[2]", 1)).is_empty());
        assert!(run(&RECORD.replace("extern u8 gTable;\n", "")).is_empty());
        assert!(run(&RECORD.replace("extern u8 gTable;", "extern u8 gTable, gOther;")).is_empty());
        assert!(run("extern u8 gTable;\ntypedef struct { s32 a; } Row;\ns32 f(s32 i) { return ((Row *)&gTable)[i].a; }\n").is_empty());
        assert!(run("extern u8 gTable;\ns32 f(s32 i) { return pick((s32 *)&gTable)[i]; }\n").is_empty());
    }
}
