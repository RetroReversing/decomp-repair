//! Give a global word and its observed aligned offset a two-member record.
//! Keep the callee argument a pointer to the first word.

use super::arm_flow_kit::{line_indent, matching, units};
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "typed_global_offset_views",
    families: &["typed_global_offset_guard", "typed_global_offset_tail"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn dereference(base: &str) -> String {
    format!(
        r"\*\s*\(\s*\(\s*s32\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*(?:{base})\s*\)\s*\+\s*({NUMBER})\s*\)\s*\)"
    )
}

fn number(s: &[char]) -> Option<usize> {
    let s = text(s);
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .map_or_else(|| s.parse().ok(), |h| usize::from_str_radix(h, 16).ok())
}

fn compact(s: &[char]) -> Vec<char> {
    s.iter().copied().filter(|c| !c.is_whitespace()).collect()
}

fn record(
    clean: &[char],
    definition: usize,
    global: &str,
    offset: usize,
) -> Option<(String, String, Edit)> {
    if !(4..=0x400).contains(&offset) || offset % 4 != 0 {
        return None;
    }
    let declared = re_m(&format!(r"^[ \t]*extern\s+s32\s+{global}\s*;"));
    let old = declared.search(&clean[..definition], 0)?;
    let ty = format!("{global}_type");
    if re(&format!(r"\b{ty}\b")).search(clean, 0).is_some() {
        return None;
    }
    let pad = if offset > 4 {
        format!(" u8 pad_4[0x{:X}];", offset - 4)
    } else {
        String::new()
    };
    let field = format!("value_{offset:x}");
    let (a, b) = span(&old, 0);
    let decl = cs(&format!(
        "typedef struct {{ s32 first;{pad} s32 {field}; }} {ty};\nextern {ty} {global};"
    ));
    Some((ty, field, (a, b, decl)))
}

fn only_uses(clean: &[char], start: usize, end: usize, name: &str, n: usize) -> bool {
    finditer(&re(&format!(r"\b{name}\b")), clean, start, end).len() == n
}

fn guard_variant(clean: &[char], open: usize, end: usize, definition: usize) -> Option<Vec<Edit>> {
    let raw = re(&dereference(&format!(r"\(\s*&\s*({IDENT})\s*\)")));
    let guard = re(&format!(
        r"\bif\s*\(\s*\(\s*({})\s*\)\s*!=\s*0\s*\)",
        dereference(&format!(r"\(\s*&\s*({IDENT})\s*\)"))
    ));
    let g = finditer(&guard, clean, open, end).into_iter().next()?;
    let (lo, hi) = span(&g, 1);
    let m = raw.match_at(&clean[lo..hi], 0)?;
    let global = text(group(&clean[lo..hi], &m, 1));
    let off = number(group(&clean[lo..hi], &m, 2))?;
    let (_, field, decl) = record(clean, definition, &global, off)?;
    // Other uses must just pass the original first-word address.
    let args = re(&format!(r"[,\(]\s*((?&)\s*{global})\s*[,\)]"));
    let mut edits = vec![decl, (lo, hi, cs(&format!("{global}.{field}")))];
    for a in finditer(&args, clean, open, end) {
        let (a, b) = span(&a, 1);
        if a < lo || a >= hi {
            edits.push((a, b, cs(&format!("&{global}.first"))));
        }
    }
    only_uses(clean, open, end, &global, edits.len() - 1).then_some(edits)
}

fn tail_variant(
    source: &[char],
    clean: &[char],
    definition: usize,
    open: usize,
    end: usize,
    statements: &[(usize, usize)],
) -> Option<Vec<Edit>> {
    let (&(store_start, store_end), before) = statements.split_last()?;
    let (&(call_start, call_end), _) = before.split_last()?;
    let call = compact(&clean[call_start..call_end]);
    let call = call
        .strip_prefix(cs("do{").as_slice())
        .and_then(|s| s.strip_suffix(cs("}while(0);").as_slice()))
        .unwrap_or(&call);
    let call_match =
        re(&format!(r"^({IDENT})\((?:({IDENT})=)?&({IDENT})\);$")).match_at(call, 0)?;
    let callee = text(group(call, &call_match, 1));
    let global = text(group(call, &call_match, 3));
    let local = call_match[4].map(|_| text(group(call, &call_match, 2)));
    let base = local
        .clone()
        .unwrap_or_else(|| format!(r"\(\s*&\s*{global}\s*\)"));
    let store = &clean[store_start..store_end];
    let m = re(&format!(r"^{}\s*=\s*(-?{NUMBER})\s*;$", dereference(&base))).match_at(store, 0)?;
    let offset = number(group(store, &m, 1))?;
    let value = text(group(store, &m, 2));
    let (ty, field, decl) = record(clean, definition, &global, offset)?;
    let proto = re_m(&format!(
        r"^[ \t]*{IDENT}\s+{callee}\s*\(\s*s32\s*\*\s*\)\s*;"
    ));
    if proto.search(&clean[..definition], 0).is_none()
        || !only_uses(
            clean,
            open,
            end,
            &global,
            if local.is_some() { 1 } else { 2 },
        )
        || re(r"\bfinal_global\b").search(clean, 0).is_some()
    {
        return None;
    }
    if let Some(local) = local {
        let local_decl = re_m(&format!(r"^[ \t]*void\s*\*\s*{local}\s*;"));
        if local_decl.search(&clean[open..call_start], 0).is_none()
            || re(&format!(r"(?&)\s*\(*\s*{local}\b"))
                .search(&clean[open..end], 0)
                .is_some()
        {
            return None;
        }
    }
    let first = statements.first()?.0;
    let indent = text(&line_indent(source, first));
    let tail = cs(&format!(
        "{callee}(&((final_global = &{global})->first));\n{indent}final_global->{field} = {value};"
    ));
    Some(vec![
        decl,
        (
            open + 1,
            open + 1,
            cs(&format!("\n{indent}{ty} *final_global;")),
        ),
        (call_start, store_end, tail),
    ])
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((definition, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(end) = matching(clean, part.opening) else {
        return vec![];
    };
    let Some(statements) = units(clean, part.opening + 1, end) else {
        return vec![];
    };
    [
        (
            "typed_global_offset_guard",
            guard_variant(clean, part.opening, end, definition),
        ),
        (
            "typed_global_offset_tail",
            tail_variant(source, clean, definition, part.opening, end, &statements),
        ),
    ]
    .into_iter()
    .filter_map(|(family, edits)| edits.map(|e| (cs(family), edit(source, &e))))
    .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_global_offset_views.variants" => {
            let v = variants(&text(args[0]), &text(args[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"))
            .into_iter()
            .map(|(_, v)| text(&v))
            .collect()
    }

    #[test]
    fn types_a_guard_without_changing_the_first_word_argument() {
        let s="extern s32 state;\nvoid f(void) {\n  if ((*((s32 *) (((char *) (&state)) + 0x10))) != 0) {\n    reset(&state, 0);\n  }\n}\n";
        let out = children(s);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s32 first; u8 pad_4[0xC]; s32 value_10;"));
        assert!(out[0].contains("if ((state.value_10) != 0)"));
        assert!(out[0].contains("reset(&state.first, 0);"));
    }

    #[test]
    fn types_a_captured_global_before_the_final_store() {
        let s="s32 reset(s32 *);\nextern s32 state;\nvoid f(void) {\n  void *p;\n  reset(p = &state);\n  *((s32 *) (((char *) p) + 0x14)) = 1;\n}\n";
        let out = children(s);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("reset(&((final_global = &state)->first));"));
        assert!(out[0].contains("final_global->value_14 = 1;"));
        assert!(children(&s.replace("0x14", "0x15")).is_empty());
        assert!(children(&s.replace("  reset(p", "  publish(&p);\n  reset(p")).is_empty());
    }
}
