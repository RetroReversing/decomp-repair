//! float_indexed_arg_stage: stage an indexed local `f32`/`float` array (or struct-wrapped float
//! array) element passed as a call argument into a fresh `f32` local, and retype the callee's
//! candidate-owned prototype parameter from an integer/unknown placeholder (`M2C_UNK`,
//! `M2C_UNK32`, `s32`, `u32`, `int`, `long`) to `f32` in one combined child (staging all matching
//! call sites of the same callee parameter together when there are several).
//!
//! On MIPS O32 (e.g. IDO 5.3 `-O2`), a float argument after a leading integer/pointer parameter is
//! passed in `$a1`–`$a3`, so m2c often gives the callee prototype `M2C_UNK32` or `s32` in that
//! slot. Passing `(&sp60[0])[idx]`, `sp60[idx]`, or `sp44.w[idx]` then emits an unwanted
//! `trunc.w.s` before `mfc1`. Changing only the prototype to `f32` lets IDO 5.3 fold the load into
//! a direct integer `lw $aN`, regressing the score and shifting downstream float temporaries.
//! Retyping the prototype parameter to `f32` and staging the indexed read(s) through a local `f32`
//! together restores `lwc1 $f0; mfc1 $aN, $f0` and realigns the subsequent float register
//! allocation (`func_802FA5F0` and `func_802D89F8` in Aero Fighters Assault under `ido-5.3 -O2`).
use std::collections::BTreeMap;

use super::{cs, RustRepairMeta};

const FAMILY: &str = "float_indexed_arg_stage";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const INT_PARAM_TYPES: &[&str] = &[
    "s32",
    "u32",
    "int",
    "unsigned int",
    "signed int",
    "long",
    "unsigned long",
    "M2C_UNK",
    "M2C_UNK32",
];

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        '[' => ('[', ']'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| {
            (i == 0 || !ident(b[i - 1] as char))
                && b.get(i + word.len()).is_none_or(|c| !ident(*c as char))
        })
        .collect()
}

fn split_top_level(s: &str) -> Vec<(usize, usize)> {
    let mut parts = vec![];
    let mut depth_p = 0i32;
    let mut depth_b = 0i32;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth_p += 1,
            ')' => depth_p -= 1,
            '[' => depth_b += 1,
            ']' => depth_b -= 1,
            ',' if depth_p == 0 && depth_b == 0 => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push((start, s.len()));
    parts
}

/// Find `typedef struct ... { ... f32 field[N]; ... } TypeName;` definitions in `prefix`.
fn find_struct_float_array_fields(prefix: &str) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for at in words(prefix, "typedef") {
        let after_td = prefix[at + "typedef".len()..].trim_start();
        let Some(after_st) = after_td.strip_prefix("struct") else {
            continue;
        };
        if after_st
            .chars()
            .next()
            .is_some_and(|c| ident(c))
        {
            continue;
        }
        let Some(rel_lb) = after_st.find('{') else {
            continue;
        };
        // Ensure no `;` between `struct` and `{` (which would be a forward typedef).
        if after_st[..rel_lb].contains(';') {
            continue;
        }
        let abs_lb = prefix.len() - after_st.len() + rel_lb;
        let Some(abs_rb) = close_of(prefix, abs_lb) else {
            continue;
        };
        let after_rb = &prefix[abs_rb + 1..];
        let Some(semi) = after_rb.find(';') else {
            continue;
        };
        let type_name = after_rb[..semi].trim();
        if type_name.is_empty() || !type_name.chars().all(ident) {
            continue;
        }
        let struct_body = &prefix[abs_lb + 1..abs_rb];
        let mut fields = vec![];
        for member in struct_body.split(';') {
            let m = member.trim();
            let rest = if let Some(r) = m.strip_prefix("f32") {
                r
            } else if let Some(r) = m.strip_prefix("float") {
                r
            } else {
                continue;
            };
            if rest.starts_with(|c: char| c.is_whitespace()) {
                let decl = rest.trim();
                if let Some(br) = decl.find('[') {
                    let fname = decl[..br].trim();
                    if !fname.is_empty() && fname.chars().all(ident) && decl.ends_with(']') {
                        fields.push(fname.to_string());
                    }
                }
            }
        }
        if !fields.is_empty() {
            map.insert(type_name.to_string(), fields);
        }
    }
    map
}

/// Find local `f32`/`float` array (or struct-wrapped float array) declarations in `body`
/// (`{ ... }`), returning `(indexed_bases, insert_pos)`.
/// `insert_pos` is the byte offset inside `body` right after the leading declaration block.
fn find_float_arrays_and_decl_end(
    body: &str,
    struct_float_fields: &BTreeMap<String, Vec<String>>,
) -> (Vec<String>, usize) {
    let mut arrays = vec![];
    let mut pos = 1usize; // skip '{'
    let mut last_decl_end = 1usize;
    for line in body[1..].split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
            pos += line.len();
            continue;
        }
        // Check if this line is a simple local declaration ending with `;` and no `=`/`(`.
        let is_decl = trimmed.ends_with(';')
            && !trimmed.contains('(')
            && !trimmed.contains('=')
            && !trimmed.starts_with("return")
            && !trimmed.starts_with("goto")
            && !trimmed.starts_with("break")
            && !trimmed.starts_with("continue")
            && trimmed.split_whitespace().count() >= 2;
        if !is_decl {
            break;
        }
        last_decl_end = pos + line.len();
        let rest_opt = if let Some(r) = trimmed.strip_prefix("f32") {
            Some(r)
        } else if let Some(r) = trimmed.strip_prefix("float") {
            Some(r)
        } else {
            None
        };
        if let Some(rest) = rest_opt {
            if rest.starts_with(|c: char| c.is_whitespace()) {
                let decl_no_semi = rest.trim().trim_end_matches(';').trim();
                if let Some(br) = decl_no_semi.find('[') {
                    let name = decl_no_semi[..br].trim();
                    if !name.is_empty() && name.chars().all(ident) && decl_no_semi.ends_with(']') {
                        arrays.push(name.to_string());
                    }
                }
            }
        } else if !struct_float_fields.is_empty() {
            let no_semi = trimmed.trim_end_matches(';').trim();
            let mut toks = no_semi.split_whitespace();
            if let (Some(ty), Some(var), None) = (toks.next(), toks.next(), toks.next()) {
                if var.chars().all(ident) {
                    if let Some(fields) = struct_float_fields.get(ty) {
                        for field in fields {
                            arrays.push(format!("{var}.{field}"));
                        }
                    }
                }
            }
        }
        pos += line.len();
    }
    (arrays, last_decl_end)
}

/// Check if `arg` is an indexed read of one of `arrays`: `arr[idx]` or `(&arr[0])[idx]`.
fn matches_indexed_float_array(arg: &str, arrays: &[String]) -> bool {
    let a = arg.trim();
    if !a.ends_with(']') {
        return false;
    }
    // Find the matching `[` for the final `]`.
    let mut depth = 0i32;
    let mut open_br = None;
    for (i, ch) in a.char_indices().rev() {
        match ch {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    open_br = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(open_br) = open_br else { return false };
    let base = a[..open_br].trim();
    if arrays.iter().any(|name| name == base) {
        return true;
    }
    // Handle `(&arr[0])` form emitted by m2c.
    if let Some(inner) = base.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        let inner = inner.trim();
        if let Some(after_amp) = inner.strip_prefix('&') {
            let after_amp = after_amp.trim();
            if let Some(sub_br) = after_amp.find('[') {
                let arr_name = after_amp[..sub_br].trim();
                let idx_part = after_amp[sub_br + 1..].strip_suffix(']').map(str::trim);
                if idx_part == Some("0") && arrays.iter().any(|name| name == arr_name) {
                    return true;
                }
            }
        }
    }
    false
}

/// Find a candidate-owned prototype for `callee` in `prefix` (`&src[..fn_start]`) with `argc`
/// parameters, and if parameter `arg_idx` is an integer/unknown placeholder, return the byte range
/// of that parameter's type and its replacement text. Returns `Some(None)` if the prototype
/// already has `f32`/`float` in that slot, or `None` if no matching prototype exists.
fn find_proto_edit(
    prefix: &str,
    callee: &str,
    argc: usize,
    arg_idx: usize,
) -> Option<Option<(usize, usize, String)>> {
    for at in words(prefix, callee) {
        let after = prefix[at + callee.len()..].trim_start();
        let paren = prefix.len() - after.len();
        if !after.starts_with('(') {
            continue;
        }
        let Some(close) = close_of(prefix, paren) else { continue };
        let tail = prefix[close + 1..].trim_start();
        if !tail.starts_with(';') {
            continue;
        }
        let params_str = &prefix[paren + 1..close];
        let parts = split_top_level(params_str);
        if parts.len() != argc {
            continue;
        }
        let (ps, pe) = parts[arg_idx];
        let raw = &params_str[ps..pe];
        let lead = raw.len() - raw.trim_start().len();
        let trimmed = raw.trim();
        if trimmed == "f32" || trimmed == "float" || trimmed.starts_with("f32 ") || trimmed.starts_with("float ") {
            return Some(None);
        }
        // Parameter may be bare type (`M2C_UNK32`) or `type name` (`s32 arg2`).
        let norm_whole = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
        if INT_PARAM_TYPES.contains(&norm_whole.as_str()) {
            let abs_start = paren + 1 + ps + lead;
            let abs_end = abs_start + trimmed.len();
            return Some(Some((abs_start, abs_end, "f32".to_string())));
        }
        if let Some(split) = trimmed.rfind(|c: char| !ident(c)) {
            let ty = trimmed[..split + 1].split_whitespace().collect::<Vec<_>>().join(" ");
            let pname = &trimmed[split + 1..];
            if !pname.is_empty() && INT_PARAM_TYPES.contains(&ty.as_str()) {
                let abs_start = paren + 1 + ps + lead;
                let abs_end = abs_start + trimmed.len();
                return Some(Some((abs_start, abs_end, format!("f32 {pname}"))));
            }
        }
    }
    None
}

fn fresh_local_name(src: &str) -> String {
    if words(src, "__repair_farg").is_empty() {
        return "__repair_farg".to_string();
    }
    for i in 2..64 {
        let cand = format!("__repair_farg_{i}");
        if words(src, &cand).is_empty() {
            return cand;
        }
    }
    "__repair_farg_tmp".to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some((fn_start, open)) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| (at, src.len() - rest.len()))
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    let body = &src[open..=end];
    let prefix = &src[..fn_start];
    let struct_float_fields = find_struct_float_array_fields(prefix);
    let (arrays, decl_end) = find_float_arrays_and_decl_end(body, &struct_float_fields);
    if arrays.is_empty() {
        return vec![];
    }

    let local_name = fresh_local_name(&src);
    let decl_abs_pos = open + decl_end;

    #[derive(Clone)]
    struct CallSite {
        stmt_abs_start: usize,
        indent: String,
        arg_abs_start: usize,
        arg_abs_end: usize,
        arg_trimmed: String,
    }

    struct Group {
        proto_edit: Option<(usize, usize, String)>,
        sites: Vec<CallSite>,
    }

    let mut group_order: Vec<(String, usize, usize)> = vec![];
    let mut groups: BTreeMap<(String, usize, usize), Group> = BTreeMap::new();

    // Scan standalone call statements in `body[decl_end..]`: `<indent>callee(args);`
    let mut line_off = decl_end;
    for line in body[decl_end..].split_inclusive('\n') {
        let trimmed = line.trim();
        let indent_len = line.len() - line.trim_start().len();
        let indent = &line[..indent_len];
        if trimmed.ends_with(");") {
            if let Some(lp) = trimmed.find('(') {
                let callee = trimmed[..lp].trim();
                if !callee.is_empty()
                    && callee.chars().all(ident)
                    && !matches!(callee, "if" | "while" | "for" | "switch" | "return")
                {
                    let abs_lp = open + line_off + indent_len + lp;
                    if let Some(abs_rp) = close_of(&src, abs_lp) {
                        if src[abs_rp + 1..].trim_start().starts_with(';') {
                            let args_str = &src[abs_lp + 1..abs_rp];
                            let arg_spans = split_top_level(args_str);
                            let argc = arg_spans.len();
                            for (arg_idx, &(as_, ae)) in arg_spans.iter().enumerate() {
                                if arg_idx == 0 {
                                    continue;
                                }
                                let raw_arg = &args_str[as_..ae];
                                let arg_trimmed = raw_arg.trim();
                                if !matches_indexed_float_array(arg_trimmed, &arrays) {
                                    continue;
                                }
                                let Some(proto_edit) = find_proto_edit(prefix, callee, argc, arg_idx)
                                else {
                                    continue;
                                };
                                let lead = raw_arg.len() - raw_arg.trim_start().len();
                                let arg_abs_start = abs_lp + 1 + as_ + lead;
                                let arg_abs_end = arg_abs_start + arg_trimmed.len();
                                let stmt_abs_start = open + line_off;
                                let key = (callee.to_string(), argc, arg_idx);
                                if !groups.contains_key(&key) {
                                    group_order.push(key.clone());
                                    groups.insert(
                                        key.clone(),
                                        Group {
                                            proto_edit,
                                            sites: vec![],
                                        },
                                    );
                                }
                                groups.get_mut(&key).unwrap().sites.push(CallSite {
                                    stmt_abs_start,
                                    indent: indent.to_string(),
                                    arg_abs_start,
                                    arg_abs_end,
                                    arg_trimmed: arg_trimmed.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
        line_off += line.len();
    }

    let apply_sites = |sites: &[&CallSite], proto_edit: &Option<(usize, usize, String)>| -> String {
        let mut child = src.clone();
        // Sites are collected in ascending byte order; apply from highest to lowest so earlier
        // offsets stay valid.
        for site in sites.iter().rev() {
            child.replace_range(site.arg_abs_start..site.arg_abs_end, &local_name);
            child.insert_str(
                site.stmt_abs_start,
                &format!("{}{local_name} = {};\n", site.indent, site.arg_trimmed),
            );
        }
        child.insert_str(decl_abs_pos, &format!("    f32 {local_name};\n"));
        if let Some((ps, pe, repl)) = proto_edit {
            child.replace_range(*ps..*pe, repl);
        }
        child
    };

    let mut out = vec![];
    for key in &group_order {
        let g = &groups[key];
        if g.sites.len() > 1 {
            let all_refs: Vec<&CallSite> = g.sites.iter().collect();
            out.push((FAMILY.to_string(), cs(&apply_sites(&all_refs, &g.proto_edit))));
            if out.len() >= LIMIT {
                return out;
            }
        }
        for site in &g.sites {
            out.push((FAMILY.to_string(), cs(&apply_sites(&[site], &g.proto_edit))));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_indexed_arg_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn stages_m2c_indexed_float_array_and_retypes_proto() {
        let src = "\
M2C_UNK callee(s32, M2C_UNK, M2C_UNK32);
extern u8 D_idx;
s32 f(void *arg0) {
    f32 sp60[10];
    callee(*(s32 *)arg0 + 0x6B8, 0x18, (&sp60[0])[D_idx]);
    return 1;
}
";
        let res = run(src, "f");
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("M2C_UNK callee(s32, M2C_UNK, f32);"), "{}", res[0]);
        assert!(res[0].contains("    f32 __repair_farg;\n"), "{}", res[0]);
        assert!(
            res[0].contains(
                "    __repair_farg = (&sp60[0])[D_idx];\n    callee(*(s32 *)arg0 + 0x6B8, 0x18, __repair_farg);"
            ),
            "{}",
            res[0]
        );
    }

    #[test]
    fn stages_plain_subscript_when_proto_already_f32() {
        let src = "\
void callee(void *, s32, f32);
extern u8 D_idx;
void f(void *arg0) {
    f32 tbl[7];
    callee(arg0, 0x18, tbl[D_idx]);
}
";
        let res = run(src, "f");
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("void callee(void *, s32, f32);"), "{}", res[0]);
        assert!(res[0].contains("    __repair_farg = tbl[D_idx];\n    callee(arg0, 0x18, __repair_farg);"), "{}", res[0]);
    }

    #[test]
    fn stages_struct_wrapped_float_array_across_multiple_call_sites() {
        let src = "\
typedef struct { f32 w[7]; } Tbl7;
s32 playMusicTrack(s32, s32, s32);
extern Tbl7 D_80327978;
extern Tbl7 D_80327994;
extern u8 sTuningIndex;
s32 f(void *arg0) {
    Tbl7 sp44;
    Tbl7 sp28;
    if (*(u8 *)((s8 *)arg0 + 0x28) == 0) {
        sp44 = D_80327978;
        playMusicTrack(*(s32 *)((s8 *)arg0 + 0x14) + 0x6B8, 6, sp44.w[sTuningIndex]);
    } else {
        sp28 = D_80327994;
        playMusicTrack(*(s32 *)((s8 *)arg0 + 0x14) + 0x6B8, 0x13, sp28.w[sTuningIndex]);
    }
    return 1;
}
";
        let res = run(src, "f");
        assert_eq!(res.len(), 3, "{res:?}");
        // First child stages both call sites together with one shared local and retyped prototype.
        assert!(res[0].contains("s32 playMusicTrack(s32, s32, f32);"), "{}", res[0]);
        assert!(res[0].contains("    f32 __repair_farg;\n"), "{}", res[0]);
        assert!(
            res[0].contains(
                "        __repair_farg = sp44.w[sTuningIndex];\n        playMusicTrack(*(s32 *)((s8 *)arg0 + 0x14) + 0x6B8, 6, __repair_farg);"
            ),
            "{}",
            res[0]
        );
        assert!(
            res[0].contains(
                "        __repair_farg = sp28.w[sTuningIndex];\n        playMusicTrack(*(s32 *)((s8 *)arg0 + 0x14) + 0x6B8, 0x13, __repair_farg);"
            ),
            "{}",
            res[0]
        );
    }

    #[test]
    fn skips_non_float_array_or_first_arg() {
        let src = "\
void callee(M2C_UNK32, M2C_UNK32);
void f(void) {
    s32 ints[7];
    f32 flts[7];
    callee(flts[0], ints[0]);
}
";
        assert!(run(src, "f").is_empty());
    }
}
