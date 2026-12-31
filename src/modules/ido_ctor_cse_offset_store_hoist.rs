//! Rust-only repair: inline a single-assignment pointer-offset local (`sp24 = (u8 *)arg0 + 0xF0;`),
//! hoist its field store immediately after the call taking that same offset expression, fold m2c's
//! comma-assigned allocator temporary (`temp_v0 = Malloc(...), arg0 = temp_v0, (temp_v0 != NULL)`),
//! and unwrap single-line `do { ... } while (0);` fences in one combined child.
//!
//! Under IDO 7.1 (`-O2`), C++ constructors that pass a subobject pointer `arg0 + OFF` to an array
//! initializer call and store the same pointer into a field (`arg0->ptr = arg0 + OFF`) let IDO
//! CSE-spill `arg0 + OFF` to `0x24($sp)` inside a `0x28` frame and reload it into `$t6` right after
//! the call. m2c recovers that spill as an explicit `void *sp24;` local and a `void *temp_v0;`
//! allocator temporary, while earlier search runs trap the function in a `do { ... } while (0);`
//! fence (removing the fence alone regresses 57 -> 522, dropping `temp_v0` alone regresses 57 -> 61,
//! and keeping `temp_v0` stalls at score 2). Applying all four edits together reaches score 0 in one
//! step (`func_8031CEA0`, `ido-7.1 -O2 -mips2 -G 0`, 57 -> 0).
use std::collections::HashSet;

use super::aero_text::{skip_ws, text, trim_span};
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, whole_group, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_ctor_cse_offset_store_hoist",
    families: &["ido_ctor_cse_offset_store_hoist"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_ctor_cse_offset_store_hoist";
const LIMIT: usize = 8;
/// The address of a member; group 1 is the pointer.
const MEMBER_ADDRESS: &str = r"(?&)\s*([A-Za-z_]\w*)\s*->\s*[A-Za-z_]\w*(?:\.[A-Za-z_]\w*)*";

const KEYWORDS: &[&str] = &[
    "return", "goto", "else", "typedef", "extern", "static", "volatile", "struct", "union",
    "enum", "case", "break", "continue", "default", "do", "while", "for", "if", "switch",
    "sizeof", "const", "register",
];

struct LocalDecl {
    start: usize,
    end: usize,
    name: String,
    is_array: bool,
}

fn collect_locals(clean: &[char], opening: usize, end: usize) -> Vec<LocalDecl> {
    let decl_re = re_m(
        r"^[ \t]*([A-Za-z_]\w*)(?:[ \t]+\*?[ \t]*|[ \t]*\*[ \t]*)([A-Za-z_]\w*)(\[[^\]]*\])?[ \t]*;[ \t]*\n?",
    );
    let mut locals = vec![];
    for m in finditer(&decl_re, clean, opening, end) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        if KEYWORDS.contains(&ty.as_str()) {
            continue;
        }
        let name = text(clean, m[4].unwrap(), m[5].unwrap());
        if KEYWORDS.contains(&name.as_str()) {
            continue;
        }
        locals.push(LocalDecl {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            name,
            is_array: m[6].is_some(),
        });
    }
    locals
}

fn word_mentions(clean: &[char], var: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let esc: String = escape(&cs(var)).into_iter().collect();
    let pat = re(&format!(r"(?<![\w.])(?<!->)\b{esc}\b"));
    finditer(&pat, clean, start, end)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn skip_ws_line(t: &[char], at: usize) -> usize {
    let mut i = at;
    while i < t.len() && t[i] != '\n' && t[i].is_whitespace() {
        i += 1;
    }
    if t.get(i) == Some(&'\n') {
        i + 1
    } else {
        at
    }
}

fn line_bounds(t: &[char], pos: usize) -> (usize, usize) {
    let ls = t[..pos].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let le = t[pos..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(t.len(), |p| pos + p + 1);
    (ls, le)
}

fn normalize_expr(s: &[char]) -> String {
    let mut cur = strip(s).to_vec();
    while whole_group(&cur) {
        cur = strip(&cur[1..cur.len() - 1]).to_vec();
    }
    cur.into_iter().filter(|c| !c.is_whitespace()).collect()
}

fn is_pointer_offset_expr(rhs: &str) -> bool {
    // a read of memory gives another value once something is stored there; a member's address (`&p->x`, not through a
    // second pointer or an index) reads nothing
    let mut left = cs(rhs);
    for m in finditer(&re(MEMBER_ADDRESS), &cs(rhs), 0, rhs.chars().count()).into_iter().rev() {
        left.splice(m[0].unwrap()..m[1].unwrap(), cs("A"));
    }
    let load = re(r"(?:^|[(+\-=&|])\s*\*|\[|->|M2C_FIELD").search(&left, 0).is_some();
    (rhs.contains('+') || rhs.contains('-')) && !rhs.contains(';') && !rhs.contains(',') && !load
}

/// Whether a pointer `rhs` takes a member's address through is given another value after `semi`: the address written
/// again further down would then be another one.
fn member_base_written(rhs: &str, clean: &[char], semi: usize, end: usize) -> bool {
    let rhs = cs(rhs);
    finditer(&re(MEMBER_ADDRESS), &rhs, 0, rhs.len()).into_iter().any(|m| {
        let base = text(&rhs, m[2].unwrap(), m[3].unwrap());
        re(&format!(r"(?<![\w.>]){base}\s*(?:(?:[-+|^*/%]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{base}\b|(?&)\s*{base}\b(?!\s*->)"))
            .search(slice(clean, semi, end), 0)
            .is_some()
    })
}

/// Unwrap single-line `do { ... } while (0);` wrappers inside the function body.
fn unwrap_do_while_zero(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let mut cur = source.to_vec();
    let mut changed = false;
    let do_empty = re(r"[ \t]*do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;[ \t]*\n?");
    let do_wrap = re(r"do\s*\{\s*([^{}\n]+?)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    for _ in 0..3 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut edits: Vec<Edit> = vec![];
        for m in finditer(&do_empty, clean, part.opening, part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
        }
        if !edits.is_empty() {
            cur = edit(&cur, &edits);
            changed = true;
            continue;
        }
        for m in finditer(&do_wrap, clean, part.opening, part.end) {
            let inner = strip(slice(&cur, m[2].unwrap(), m[3].unwrap())).to_vec();
            edits.push((m[0].unwrap(), m[1].unwrap(), inner));
        }
        if edits.is_empty() {
            break;
        }
        cur = edit(&cur, &edits);
        changed = true;
    }
    changed.then_some(cur)
}

/// Fold `(temp = Malloc(SZ), arg = temp, (temp != NULL))` into `(arg = Malloc(SZ), (arg != NULL))`
/// and drop the now-unused `temp` declaration.
fn collapse_comma_malloc_temp(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let locals = collect_locals(clean, part.opening, part.end);
    let pat = re(&format!(
        r"\(\s*({IDENT})\s*=\s*({IDENT}\s*\([^;{{}}]*\))\s*,\s*({IDENT})\s*=\s*\1\s*,\s*(\(?\s*\1\s*!=\s*(?:NULL|0)\s*\)?)\s*\)"
    ));
    let m = finditer(&pat, clean, part.opening, part.end).into_iter().next()?;
    let tmp = text(clean, m[2].unwrap(), m[3].unwrap());
    let call_s = text(source, m[4].unwrap(), m[5].unwrap());
    let dst = text(clean, m[6].unwrap(), m[7].unwrap());
    if tmp == dst {
        return None;
    }
    let tmp_decl = locals.iter().find(|l| !l.is_array && l.name == tmp)?;
    // Ensure `tmp` only appears in its declaration and inside this single comma expression.
    let mentions = word_mentions(clean, &tmp, part.opening, part.end);
    let m_start = m[0].unwrap();
    let m_end = m[1].unwrap();
    let outside = mentions.iter().any(|&(a, b)| {
        let in_decl = tmp_decl.start <= a && b <= tmp_decl.end;
        let in_expr = m_start <= a && b <= m_end;
        !in_decl && !in_expr
    });
    if outside {
        return None;
    }
    let cond_raw = text(source, m[8].unwrap(), m[9].unwrap());
    let has_parens = cond_raw.trim().starts_with('(') && cond_raw.trim().ends_with(')');
    let repl = if has_parens {
        format!("({dst} = {call_s}, ({dst} != NULL))")
    } else {
        format!("({dst} = {call_s}, {dst} != NULL)")
    };
    let edits = vec![
        (tmp_decl.start, tmp_decl.end, vec![]),
        (m_start, m_end, cs(&repl)),
    ];
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let locals = collect_locals(clean, part.opening, part.end);
    if locals.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for d in &locals {
        if d.is_array {
            continue;
        }
        let mentions = word_mentions(clean, &d.name, part.opening, part.end);
        // Need declaration + assignment + at least 1 store use (possibly also call use).
        if mentions.len() < 3 || mentions.len() > 5 {
            continue;
        }
        if !(d.start <= mentions[0].0 && mentions[0].1 <= d.end) {
            continue;
        }
        // Second mention must be standalone `var = <offset_expr>;`
        let (a1, b1) = mentions[1];
        let (assign_ls, _) = line_bounds(clean, a1);
        if !clean[assign_ls..a1].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let eq = skip_ws(clean, b1);
        if clean.get(eq) != Some(&'=') || clean.get(eq + 1) == Some(&'=') {
            continue;
        }
        let Some(semi) = (eq..part.end).find(|&i| clean[i] == ';') else {
            continue;
        };
        let (ra, rb) = trim_span(clean, eq + 1, semi);
        let rhs = text(source, ra, rb);
        if !is_pointer_offset_expr(&rhs) || member_base_written(&rhs, clean, semi, part.end) {
            continue;
        }
        let rhs_norm = normalize_expr(&cs(&rhs));
        let assign_end = skip_ws_line(clean, semi + 1);

        // Find the store statement `... = var;` among remaining uses.
        let mut store_stmt: Option<(usize, usize, usize, usize)> = None; // (ls, le, ua, ub)
        let mut other_uses: Vec<(usize, usize)> = vec![];
        let mut valid = true;
        for &(ua, ub) in &mentions[2..] {
            if ua <= semi {
                valid = false;
                break;
            }
            let (ls, le) = line_bounds(clean, ua);
            let before = text(clean, ls, ua);
            let after = text(clean, ub, le);
            if before.trim_end().ends_with('=')
                && !before.trim_end().ends_with("==")
                && !before.trim_end().ends_with("!=")
                && after.trim() == ";"
            {
                if store_stmt.is_some() {
                    valid = false;
                    break;
                }
                store_stmt = Some((ls, le, ua, ub));
            } else {
                other_uses.push((ua, ub));
            }
        }
        let Some((store_ls, store_le, store_ua, store_ub)) = store_stmt else {
            continue;
        };
        if !valid {
            continue;
        }

        // Find a call line between `assign_end` and `store_ls` that passes `rhs` (or `d.name`).
        let call_re = re_m(&format!(r"^[ \t]*{IDENT}\s*\(([^\n;]*)\)\s*;[ \t]*\n?"));
        let mut call_end: Option<usize> = None;
        for cm in finditer(&call_re, clean, assign_end, store_ls) {
            let args_s = group(source, &cm, 1);
            let args_norm: String = args_s.iter().filter(|c| !c.is_whitespace()).collect();
            let cm_start = cm[0].unwrap();
            let cm_end = cm[1].unwrap();
            let uses_var = other_uses.iter().any(|&(ua, ub)| cm_start <= ua && ub <= cm_end);
            if uses_var || args_norm.contains(&rhs_norm) {
                call_end = Some(cm_end);
                break;
            }
        }
        let Some(hoist_at) = call_end else {
            continue;
        };

        // Build the inlined store line: replace `var` with `rhs` inside `store_ls..store_le`.
        let mut new_store = Vec::new();
        new_store.extend_from_slice(&source[store_ls..store_ua]);
        new_store.extend(rhs.chars());
        new_store.extend_from_slice(&source[store_ub..store_le]);
        if !new_store.ends_with(&['\n']) {
            new_store.push('\n');
        }

        let mut edits: Vec<Edit> = vec![
            (d.start, d.end, vec![]),
            (assign_ls, assign_end, vec![]),
            (store_ls, store_le, vec![]),
        ];
        for &(ua, ub) in &other_uses {
            edits.push((ua, ub, cs(&rhs)));
        }
        edits.push((hoist_at, hoist_at, new_store));

        let v_hoist = edit(source, &edits);
        let v_temp = collapse_comma_malloc_temp(&v_hoist, name);
        let v_temp_or_hoist = v_temp.as_ref().unwrap_or(&v_hoist);
        let v_full = unwrap_do_while_zero(v_temp_or_hoist, name);

        // Emit the full combined child first so IDO constructors escape `do {} while (0)` + frame traps in 1 step.
        if let Some(full) = v_full {
            if full != source && seen.insert(full.clone()) {
                out.push((cs(FAMILY), full));
            }
        }
        if let Some(vt) = v_temp {
            if vt != source && seen.insert(vt.clone()) {
                out.push((cs(FAMILY), vt));
            }
        }
        if let Some(v_dw) = unwrap_do_while_zero(&v_hoist, name) {
            if v_dw != source && seen.insert(v_dw.clone()) {
                out.push((cs(FAMILY), v_dw));
            }
        }
        if v_hoist != source && seen.insert(v_hoist.clone()) {
            out.push((cs(FAMILY), v_hoist));
        }

        if out.len() >= LIMIT {
            break;
        }
    }

    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_ctor_cse_offset_store_hoist.variants" => {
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
    fn inlines_sp24_hoists_store_folds_malloc_temp_and_unwraps_fence() {
        let src = cs(concat!(
            "void *func_8031CEA0(void *arg0) {\n",
            "    void *sp24;\n",
            "    void *temp_v0;\n",
            "\n",
            "    if ((arg0 != NULL) || (temp_v0 = SystemHeap_Malloc(0x21C), arg0 = temp_v0, (temp_v0 != NULL))) {\n",
            "        func_8031C3FC(arg0);\n",
            "        sp24 = ((unsigned char *) arg0 + 0xF0);\n",
            "        SystemHeap_RunBlockFunc8(((unsigned char *) arg0 + 0xF0), 0x19, 0xC, &func_8028A440);\n",
            "        M2C_FIELD(arg0, s16 *, 0xBC) = 9;\n",
            "        M2C_FIELD(arg0, M2C_UNK **, 0xB8) = &D_8032FA4C;\n",
            "        M2C_FIELD(arg0, s16 *, 0xE4) = 1;\n",
            "        M2C_FIELD(arg0, s16 *, 0xE6) = 0x19;\n",
            "        M2C_FIELD(arg0, void **, 0xB4) = sp24;\n",
            "        M2C_FIELD(arg0, f32 *, 0xD4) = 3.0f;\n",
            "        do { func_8031CF94(arg0); } while (0);\n",
            "    }\n",
            "    return arg0;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_8031CEA0"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(!first.contains("sp24"), "{first}");
        assert!(!first.contains("temp_v0"), "{first}");
        assert!(!first.contains("while (0)"), "{first}");
        assert!(
            first.contains("(arg0 = SystemHeap_Malloc(0x21C), (arg0 != NULL))"),
            "{first}"
        );
        let call_pos = first.find("SystemHeap_RunBlockFunc8(").unwrap();
        let store_pos = first
            .find("M2C_FIELD(arg0, void **, 0xB4) = ((unsigned char *) arg0 + 0xF0);")
            .unwrap();
        let bc_pos = first.find("M2C_FIELD(arg0, s16 *, 0xBC) = 9;").unwrap();
        assert!(call_pos < store_pos && store_pos < bc_pos, "{first}");
    }

    #[test]
    fn ignores_non_offset_local() {
        let src = cs(concat!(
            "void *f(void *arg0) {\n",
            "    void *sp24;\n",
            "    sp24 = arg0;\n",
            "    Run(arg0, 1);\n",
            "    *(void **)((u8 *)arg0 + 0xB4) = sp24;\n",
            "    return arg0;\n",
            "}\n",
        ));
        assert!(variants(&src, &cs("f")).is_empty());
    }
    #[test]
    fn a_value_read_from_memory_is_not_an_offset() {
        assert!(is_pointer_offset_expr("(u8 *)arg0 + 0xF0"));
        assert!(!is_pointer_offset_expr("*(s32 *)(D_1 + 0x20)"));
        assert!(!is_pointer_offset_expr("M2C_FIELD(arg0, s32 *, 4) + 1"));
    }

    #[test]
    fn a_members_address_is_an_offset_and_reads_nothing() {
        assert!(is_pointer_offset_expr("&arg0->unkF0"));
        assert!(is_pointer_offset_expr("(void *) &arg0->pos.x"));
        assert!(!is_pointer_offset_expr("&arg0->next->unkF0"));
        assert!(!is_pointer_offset_expr("&arg0->rows[2]"));
        assert!(!is_pointer_offset_expr("flags & arg0->mask"));
        let body = |middle: &str| {
            cs(&format!("void *f(Obj *arg0) {{\n    void *sp24;\n\n    sp24 = &arg0->unkF0;\n    Run(&arg0->unkF0, 1);\n{middle}    arg0->ptr = sp24;\n    return 0;\n}}\n"))
        };
        let out = variants(&body("    Other(2);\n"), &cs("f"));
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("arg0->ptr = &arg0->unkF0;") && !first.contains("sp24"), "{first}");
        assert!(variants(&body("    arg0 = Next();\n"), &cs("f")).is_empty());
    }
}
