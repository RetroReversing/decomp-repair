//! Rust-only repair: m2c's guarded record-pointer walk (`goto` or `do`/`while` loop) over a global
//! symbol with raw byte-offset field reads, rewritten back as an indexed `for` loop over a typed
//! record struct.
//!
//! m2c emits a counted loop over a global array of structs as a typed pointer stepped by the record
//! stride beside a separate index counter, under an entry guard on the bound, and a search often
//! leaves `__base_*` symbol-address aliases and `/*__repair_loop_weight*/do { ... } while (0);`
//! fences around it:
//!
//! ```c
//! __base_N = &gCount;
//! temp = arg0; /*__repair_loop_weight*/do { temp += arg1; } while (0);
//! if ((*__base_N) > 0) {
//!     i = 0;
//!     p = &gTable;
//! loop_2:
//!     lo = (*(u32 *)((char *)(p) + 0));
//!     if ((temp >= lo) && (temp < (u32)(*(u32 *)((char *)(p) + 4)))) {
//!         return 0;
//!     }
//!     i += 1;
//!     if ((arg0 >= lo) && (arg0 < (u32)(*(u32 *)((char *)(p) + 4)))) {
//!         return 0;
//!     }
//!     p += 2;
//!     if (i >= (*__base_N)) {
//!         goto __shared_return_1;
//!     }
//!     goto loop_2;
//! }
//! __shared_return_1:
//! return 1;
//! ```
//!
//! Rewriting this to a `typedef struct { u32 f0; u32 f4; } __repair_rec_gTable;` and
//! `for (i = 0; i < gCount; i++) { ... ((__repair_rec_gTable *)&gTable)[i].f0 ... }` lets IDO's
//! loop optimizer strength-reduce the record cursor itself, fixing the register allocation of the
//! bound, cursor, and loaded fields together (135 -> 0 on an N64 IDO 7.1 `-O2` range checker where
//! none of the individual cleanups alone could fix the 3-way register rotation).
use std::collections::BTreeMap;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::scaffold_strip::unfence;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "record_cursor_goto_for",
    families: &["record_cursor_goto_for"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "record_cursor_goto_for";
const ID: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn words(t: &[char], name: &str) -> Vec<(usize, usize)> {
    let p = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(name));
    finditer(&re(&p), t, 0, t.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn matching(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn line_span(t: &[char], s: usize, e: usize) -> (usize, usize) {
    let mut a = s;
    while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
        a -= 1;
    }
    let mut b = e;
    while b < t.len() && (t[b] == ' ' || t[b] == '\t') {
        b += 1;
    }
    if (a == 0 || t[a - 1] == '\n') && b < t.len() && t[b] == '\n' {
        (a, b + 1)
    } else {
        (s, e)
    }
}

fn parse_num(text: &str) -> Option<usize> {
    let t = text.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

fn scalar_size_align(ty: &str) -> Option<(usize, usize)> {
    let norm = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    if norm.ends_with('*') {
        return Some((4, 4));
    }
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some((1, 1)),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some((2, 2)),
        "s32" | "u32" | "int" | "signed int" | "unsigned int" | "unsigned" | "f32" | "float"
        | "long" | "unsigned long" => Some((4, 4)),
        "s64" | "u64" | "f64" | "double" => Some((8, 8)),
        _ => None,
    }
}

/// Inline single-assignment `__base_* = &SYM;` pointer aliases read only via `(*alias)` / `*alias`.
fn inline_base_aliases(source: &[char], name: &[char]) -> Option<Text> {
    let v = view(source, name)?;
    let clean = &v.clean;
    let body_s = v.opening + 1;
    let body_e = v.end - 1;

    let decl_re =
        re_m(r"^[ \t]*(?:const[ \t]+)?([A-Za-z_][\w \t]*?)[ \t]*\*[ \t]*(__base_\w+)[ \t]*;[ \t]*$");
    let mut edits: Vec<(usize, usize, Text)> = vec![];

    for dm in finditer(&decl_re, clean, body_s, body_e) {
        let decl_s = dm[0].unwrap();
        let decl_e = dm[1].unwrap();
        let alias = st(&source[dm[4].unwrap()..dm[5].unwrap()]);

        let init_re = re_m(&format!(
            r"^[ \t]*{}[ \t]*=[ \t]*&[ \t]*({ID})[ \t]*;[ \t]*$",
            regex_escape(&alias)
        ));
        let inits = finditer(&init_re, clean, body_s, body_e);
        if inits.len() != 1 {
            continue;
        }
        let init_s = inits[0][0].unwrap();
        let init_e = inits[0][1].unwrap();
        let sym = st(&source[inits[0][2].unwrap()..inits[0][3].unwrap()]);

        // Every other occurrence of `alias` in the body must be `(*alias)` or `*alias`.
        let deref_re = re(&format!(
            r"\(\s*\*\s*{}\s*\)|\*\s*{}(?!\w)",
            regex_escape(&alias),
            regex_escape(&alias)
        ));
        let derefs: Vec<_> = finditer(&deref_re, clean, body_s, body_e)
            .into_iter()
            .filter(|dr| {
                let s = dr[0].unwrap();
                let e = dr[1].unwrap();
                !(s >= decl_s && e <= decl_e) && !(s >= init_s && e <= init_e)
            })
            .collect();
        let all_refs = words(clean, &alias);
        // Expected: 1 in decl + 1 in init + 1 per deref.
        if all_refs.len() != 2 + derefs.len() || derefs.is_empty() {
            continue;
        }

        let (ds, de) = line_span(source, decl_s, decl_e);
        let (is, ie) = line_span(source, init_s, init_e);
        edits.push((ds, de, vec![]));
        edits.push((is, ie, vec![]));
        for dr in derefs {
            edits.push((dr[0].unwrap(), dr[1].unwrap(), cs(&sym)));
        }
    }

    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(s, _, _)| *s);
    // Reject overlapping edits defensively.
    for w in edits.windows(2) {
        if w[0].1 > w[1].0 {
            return None;
        }
    }
    Some(edit(source, &edits))
}

#[derive(Clone, Debug)]
struct FieldAccess {
    start: usize,
    end: usize,
    offset: usize,
    ty: String,
    size: usize,
    align: usize,
}

fn collect_ptr_accesses(
    clean: &[char],
    source: &[char],
    ptr: &str,
    elem_size: usize,
    body_s: usize,
    body_e: usize,
) -> Option<Vec<FieldAccess>> {
    let ep = regex_escape(ptr);
    // Pattern 1: optional outer parens around `*(Type *)((char|u8|s8 *)(ptr) + off)`
    let byte_off_re = re(&format!(
        r"\(?\s*\*\s*\(\s*([A-Za-z_][\w\s]*?)\s*\*\s*\)\s*\(\s*\(\s*(?:char|u8|s8|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*\(?\s*{ep}\s*\)?\s*\+\s*(0x[0-9A-Fa-f]+|\d+)[uUlL]*\s*\)\s*\)?"
    ));
    // Pattern 2: `*(Type *)(ptr)` or `*(Type *)ptr` (offset 0)
    let deref0_re = re(&format!(
        r"\(?\s*\*\s*\(\s*([A-Za-z_][\w\s]*?)\s*\*\s*\)\s*\(?\s*{ep}\s*\)?\s*\)?"
    ));
    // Pattern 3: `ptr[k]` (offset k * elem_size) — only when not inside pattern 1/2.
    let idx_re = re(&format!(r"(?<![\w.>]){ep}\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\]"));

    let mut accesses: Vec<FieldAccess> = vec![];
    let mut covered: Vec<(usize, usize)> = vec![];

    for m in finditer(&byte_off_re, clean, body_s, body_e) {
        let mut s = m[0].unwrap();
        let mut e = m[1].unwrap();
        while e > s && source[e - 1].is_whitespace() {
            e -= 1;
        }
        // Balance outer parens if only one side was matched.
        let starts_p = source[s] == '(';
        let ends_p = source[e - 1] == ')';
        if starts_p && !ends_p {
            s += 1;
            while s < e && source[s].is_whitespace() {
                s += 1;
            }
        } else if !starts_p && ends_p {
            e -= 1;
            while e > s && source[e - 1].is_whitespace() {
                e -= 1;
            }
        }
        let ty = st(&source[m[2].unwrap()..m[3].unwrap()]).trim().to_string();
        let off = parse_num(&st(&source[m[4].unwrap()..m[5].unwrap()]))?;
        let (size, align) = scalar_size_align(&ty)?;
        covered.push((s, e));
        accesses.push(FieldAccess { start: s, end: e, offset: off, ty, size, align });
    }

    for m in finditer(&deref0_re, clean, body_s, body_e) {
        let mut s = m[0].unwrap();
        let mut e = m[1].unwrap();
        while e > s && source[e - 1].is_whitespace() {
            e -= 1;
        }
        if covered.iter().any(|&(cs, ce)| s < ce && e > cs) {
            continue;
        }
        let starts_p = source[s] == '(';
        let ends_p = source[e - 1] == ')';
        if starts_p && !ends_p {
            s += 1;
            while s < e && source[s].is_whitespace() {
                s += 1;
            }
        } else if !starts_p && ends_p {
            e -= 1;
            while e > s && source[e - 1].is_whitespace() {
                e -= 1;
            }
        }
        let ty = st(&source[m[2].unwrap()..m[3].unwrap()]).trim().to_string();
        let (size, align) = scalar_size_align(&ty)?;
        covered.push((s, e));
        accesses.push(FieldAccess { start: s, end: e, offset: 0, ty, size, align });
    }

    if elem_size > 0 {
        for m in finditer(&idx_re, clean, body_s, body_e) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            if covered.iter().any(|&(cs, ce)| s < ce && e > cs) {
                continue;
            }
            let k = parse_num(&st(&source[m[2].unwrap()..m[3].unwrap()]))?;
            let ty = match elem_size {
                1 => "u8",
                2 => "u16",
                4 => "u32",
                8 => "u64",
                _ => return None,
            }
            .to_string();
            covered.push((s, e));
            accesses.push(FieldAccess {
                start: s,
                end: e,
                offset: k * elem_size,
                ty,
                size: elem_size,
                align: elem_size,
            });
        }
    }

    // Every mention of `ptr` inside `body_s..body_e` must belong to one of these accesses.
    let all_in_body = words(clean, ptr)
        .into_iter()
        .filter(|&(ws, we)| ws >= body_s && we <= body_e)
        .collect::<Vec<_>>();
    if all_in_body.is_empty() {
        return None;
    }
    for (ws, we) in all_in_body {
        if !covered.iter().any(|&(cs, ce)| ws >= cs && we <= ce) {
            return None;
        }
    }

    accesses.sort_by_key(|a| a.start);
    Some(accesses)
}

fn build_struct_typedef(
    struct_name: &str,
    stride: usize,
    accesses: &[FieldAccess],
) -> Option<String> {
    let mut fields: BTreeMap<usize, (String, usize, usize)> = BTreeMap::new();
    for a in accesses {
        if a.offset + a.size > stride || a.offset % a.align != 0 {
            return None;
        }
        if let Some((prev_ty, prev_sz, _)) = fields.get(&a.offset) {
            if prev_ty != &a.ty || *prev_sz != a.size {
                return None;
            }
        } else {
            fields.insert(a.offset, (a.ty.clone(), a.size, a.align));
        }
    }
    // Must represent a record layout (either >=2 distinct fields, or a single field smaller than stride).
    if fields.is_empty() {
        return None;
    }
    if fields.len() == 1 && fields.values().next().unwrap().1 == stride {
        return None;
    }

    let mut lines = vec!["typedef struct {".to_string()];
    let mut cur = 0usize;
    for (&off, (ty, sz, _align)) in &fields {
        if off < cur {
            return None; // Overlapping fields.
        }
        if off > cur {
            lines.push(format!("    u8 _pad_{cur:x}[{}];", off - cur));
        }
        lines.push(format!("    {ty} f{off:x};"));
        cur = off + sz;
    }
    if cur < stride {
        lines.push(format!("    u8 _pad_{cur:x}[{}];", stride - cur));
    }
    lines.push(format!("}} {struct_name};"));
    Some(lines.join("\n"))
}

fn is_extern_array(source: &[char], sym: &str) -> bool {
    let p = format!(r"\bextern\b[^;\n]*\b{}\s*\[", regex_escape(sym));
    !finditer(&re(&p), source, 0, source.len()).is_empty()
}

fn rewrite(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let clean = &v.clean;
    let body_s = v.opening + 1;
    let body_e = v.end - 1;
    // Start of the function header line before `v.opening`.
    let mut fn_start = v.opening;
    while fn_start > 0 && source[fn_start - 1] != '\n' {
        fn_start -= 1;
    }

    // Find all local pointer declarations: `Type *ptr;`
    let ptr_decl_re = re_m(
        r"^[ \t]*(?:const[ \t]+)?([A-Za-z_][\w \t]*?)[ \t]*\*[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*$",
    );
    let mut ptr_decls: Vec<(String, usize, usize, usize)> = vec![];
    for m in finditer(&ptr_decl_re, clean, body_s, body_e) {
        let ty = st(&source[m[2].unwrap()..m[3].unwrap()]).trim().to_string();
        let ptr = st(&source[m[4].unwrap()..m[5].unwrap()]);
        if let Some((elem_sz, _)) = scalar_size_align(&ty) {
            ptr_decls.push((ptr, elem_sz, m[0].unwrap(), m[1].unwrap()));
        }
    }
    if ptr_decls.is_empty() {
        return vec![];
    }

    // Match guarded `if (<bound> > 0) {` or `if (<bound> != 0) {`
    let guard_re = re(r"if\s*\(\s*\(?\s*([A-Za-z_]\w*)\s*\)?\s*(>|!=)\s*0\s*\)\s*\{");
    let mut out = vec![];

    for gm in finditer(&guard_re, clean, body_s, body_e) {
        let if_s = gm[0].unwrap();
        let bound = st(&source[gm[2].unwrap()..gm[3].unwrap()]);
        let guard_op = st(&source[gm[4].unwrap()..gm[5].unwrap()]);
        let open_brace = gm[1].unwrap() - 1;
        let Some(if_e) = matching(clean, open_brace) else {
            continue;
        };

        // Inside the `if`: look for `<idx> = 0;` and `<ptr> = &<sym>;` (or `<ptr> = <sym>;`), in either order,
        // followed by `<label>:` or `do {`.
        let inner_s = open_brace + 1;
        let inner_e = if_e - 1;

        let init_re = re(&format!(
            r"^\s*(?:({ID})\s*=\s*0\s*;\s*({ID})\s*=\s*(&?)\s*({ID})\s*;|({ID})\s*=\s*(&?)\s*({ID})\s*;\s*({ID})\s*=\s*0\s*;)\s*"
        ));
        let inits = finditer(&init_re, &clean[inner_s..inner_e], 0, inner_e - inner_s);
        let Some(im) = inits.first() else {
            continue;
        };
        if im[0].unwrap() != 0 {
            continue;
        }
        let (idx, ptr, sym) = if let (Some(a), Some(b)) = (im[2], im[3]) {
            (
                st(&source[inner_s + a..inner_s + b]),
                st(&source[inner_s + im[4].unwrap()..inner_s + im[5].unwrap()]),
                st(&source[inner_s + im[8].unwrap()..inner_s + im[9].unwrap()]),
            )
        } else {
            (
                st(&source[inner_s + im[16].unwrap()..inner_s + im[17].unwrap()]),
                st(&source[inner_s + im[10].unwrap()..inner_s + im[11].unwrap()]),
                st(&source[inner_s + im[14].unwrap()..inner_s + im[15].unwrap()]),
            )
        };

        let Some(&(_, elem_size, ptr_decl_s, ptr_decl_e)) =
            ptr_decls.iter().find(|(p, _, _, _)| p == &ptr)
        else {
            continue;
        };

        // Ensure `ptr` is not referenced outside `if_s..if_e` (except its declaration).
        let ptr_all = words(clean, &ptr);
        if ptr_all.iter().any(|&(ws, we)| {
            !(ws >= ptr_decl_s && we <= ptr_decl_e) && !(ws >= if_s && we <= if_e)
        }) {
            continue;
        }

        // Parse loop form after the two inits.
        let after_inits = inner_s + im[1].unwrap();

        // Form A: backward goto loop:
        //   <label>:
        //       <body>
        //       if (<idx> >= <bound>) { goto <exit_lbl>; }
        //       goto <label>;
        // Form B: backward goto loop:
        //   <label>:
        //       <body>
        //       if (<idx> < <bound>) { goto <label>; }
        // Form C: `do { <body> } while (<idx> < <bound>);`
        let goto_label_re = re(&format!(r"^({ID})\s*:\s*\n?"));
        let do_re = re(r"^do\s*\{");

        let (loop_body_s, loop_body_e, exit_label_opt) = if let Some(lm) =
            finditer(&goto_label_re, &clean[after_inits..inner_e], 0, inner_e - after_inits).first()
        {
            if lm[0].unwrap() != 0 {
                continue;
            }
            let lbl = st(&source[after_inits + lm[2].unwrap()..after_inits + lm[3].unwrap()]);
            let body_start = after_inits + lm[1].unwrap();
            let elbl = regex_escape(&lbl);
            let eidx = regex_escape(&idx);
            let ebound = regex_escape(&bound);

            let tail_exit_re = re(&format!(
                r"if\s*\(\s*{eidx}\s*>=\s*\(?\s*{ebound}\s*\)?\s*\)\s*\{{\s*goto\s+({ID})\s*;\s*\}}\s*goto\s+{elbl}\s*;\s*$"
            ));
            let tail_back_re = re(&format!(
                r"if\s*\(\s*{eidx}\s*<\s*\(?\s*{ebound}\s*\)?\s*\)\s*\{{\s*goto\s+{elbl}\s*;\s*\}}\s*$"
            ));
            if let Some(tm) = finditer(&tail_exit_re, clean, body_start, inner_e).first() {
                let exit_lbl = st(&source[tm[2].unwrap()..tm[3].unwrap()]);
                // No other jumps to `lbl` inside the body.
                if !words(clean, &lbl)
                    .iter()
                    .all(|&(ws, we)| ws < body_start || ws >= tm[0].unwrap() || we <= body_start)
                {
                    continue;
                }
                (body_start, tm[0].unwrap(), Some(exit_lbl))
            } else if let Some(tm) = finditer(&tail_back_re, clean, body_start, inner_e).first() {
                if !words(clean, &lbl)
                    .iter()
                    .all(|&(ws, we)| ws < body_start || ws >= tm[0].unwrap() || we <= body_start)
                {
                    continue;
                }
                (body_start, tm[0].unwrap(), None)
            } else {
                continue;
            }
        } else if let Some(dm) =
            finditer(&do_re, &clean[after_inits..inner_e], 0, inner_e - after_inits).first()
        {
            if dm[0].unwrap() != 0 {
                continue;
            }
            let do_open = after_inits + dm[1].unwrap() - 1;
            let Some(do_close) = matching(clean, do_open) else {
                continue;
            };
            let eidx = regex_escape(&idx);
            let ebound = regex_escape(&bound);
            let while_re = re(&format!(
                r"^\s*while\s*\(\s*{eidx}\s*<\s*\(?\s*{ebound}\s*\)?\s*\)\s*;\s*$"
            ));
            if finditer(&while_re, &clean[do_close..inner_e], 0, inner_e - do_close).is_empty() {
                continue;
            }
            (do_open + 1, do_close - 1, None)
        } else {
            continue;
        };

        // Guard compatibility: `> 0` for signed or `!= 0` for unsigned/general.
        let _ = guard_op;

        // Disallow `continue;` inside the loop body (would skip pointer step).
        if !words(clean, "continue")
            .into_iter()
            .filter(|&(ws, we)| ws >= loop_body_s && we <= loop_body_e)
            .collect::<Vec<_>>()
            .is_empty()
        {
            continue;
        }

        // Find the single `<ptr> += <step>;` at the end of the loop body.
        let ptr_step_re = re_m(&format!(
            r"^[ \t]*{}[ \t]*\+=[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*;[ \t]*$",
            regex_escape(&ptr)
        ));
        let ptr_steps = finditer(&ptr_step_re, clean, loop_body_s, loop_body_e);
        if ptr_steps.len() != 1 {
            continue;
        }
        let ps_s = ptr_steps[0][0].unwrap();
        let ps_e = ptr_steps[0][1].unwrap();
        let Some(step_units) = parse_num(&st(&source[ptr_steps[0][2].unwrap()..ptr_steps[0][3].unwrap()])) else {
            continue;
        };
        let stride = step_units * elem_size;
        if stride == 0 {
            continue;
        }
        // Only whitespace between `ptr += step;` and `loop_body_e`.
        if !clean[ps_e..loop_body_e].iter().all(|c| c.is_whitespace()) {
            continue;
        }

        // Find the single `<idx> += 1;` or `<idx>++;` in the loop body.
        let idx_step_re = re_m(&format!(
            r"^[ \t]*(?:{0}[ \t]*\+=[ \t]*1|{0}[ \t]*\+\+|\+\+[ \t]*{0})[ \t]*;[ \t]*$",
            regex_escape(&idx)
        ));
        let idx_steps = finditer(&idx_step_re, clean, loop_body_s, loop_body_e);
        if idx_steps.len() != 1 {
            continue;
        }
        let is_s = idx_steps[0][0].unwrap();
        let is_e = idx_steps[0][1].unwrap();

        // Safety: `<idx>` must not be read or written anywhere else inside `loop_body_s..loop_body_e`
        // (so moving `<idx>++` to the `for` header preserves exact semantics), and must not be read after `if_e`.
        let idx_in_body = words(clean, &idx)
            .into_iter()
            .filter(|&(ws, we)| ws >= loop_body_s && we <= loop_body_e)
            .collect::<Vec<_>>();
        if idx_in_body.iter().any(|&(ws, we)| !(ws >= is_s && we <= is_e)) {
            continue;
        }
        let idx_after = words(clean, &idx)
            .into_iter()
            .filter(|&(ws, _)| ws >= if_e && ws < body_e)
            .collect::<Vec<_>>();
        if !idx_after.is_empty() {
            continue;
        }

        // Collect all field accesses through `ptr` in `loop_body_s..ps_s`.
        let Some(accesses) = collect_ptr_accesses(clean, source, &ptr, elem_size, loop_body_s, ps_s)
        else {
            continue;
        };

        let struct_name = format!("__repair_rec_{sym}");
        if !words(clean, &struct_name).is_empty() {
            continue;
        }
        let Some(typedef_block) = build_struct_typedef(&struct_name, stride, &accesses) else {
            continue;
        };

        let sym_addr = if is_extern_array(source, &sym) {
            sym.clone()
        } else {
            format!("&{sym}")
        };

        // Rewrite the loop body: replace each `ptr` field access with `((Struct *)&sym)[idx].fOff`,
        // and remove `idx += 1;` and `ptr += step;`.
        let mut body_edits: Vec<(usize, usize, String)> = vec![];
        for a in &accesses {
            body_edits.push((
                a.start,
                a.end,
                format!("(({struct_name} *){sym_addr})[{idx}].f{:x}", a.offset),
            ));
        }
        let (is_ls, is_le) = line_span(source, is_s, is_e);
        body_edits.push((is_ls, is_le, String::new()));
        let (ps_ls, ps_le) = line_span(source, ps_s, ps_e);
        body_edits.push((ps_ls, ps_le, String::new()));
        body_edits.sort_by_key(|(s, _, _)| *s);
        if body_edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }

        let mut new_body = String::new();
        let mut cur = loop_body_s;
        for (es, ee, rep) in body_edits {
            if es > cur {
                new_body.push_str(&st(&source[cur..es]));
            }
            new_body.push_str(&rep);
            cur = ee;
        }
        if cur < loop_body_e {
            new_body.push_str(&st(&source[cur..loop_body_e]));
        }

        // Determine indentation of the `if` statement.
        let mut line_start = if_s;
        while line_start > 0 && source[line_start - 1] != '\n' {
            line_start -= 1;
        }
        let indent_str: String = source[line_start..if_s].iter().collect();

        let for_loop = format!(
            "for ({idx} = 0; {idx} < {bound}; {idx}++) {{\n{}\n{indent_str}}}",
            new_body.trim_matches('\n')
        );

        // Build top-level edits: insert typedef before function, remove `ptr` decl, replace `if` with `for`,
        // and optionally remove now-unused `exit_label:` right after `if_e`.
        let mut top_edits: Vec<(usize, usize, Text)> = vec![];
        top_edits.push((fn_start, fn_start, cs(&format!("{typedef_block}\n\n"))));
        let (pds, pde) = line_span(source, ptr_decl_s, ptr_decl_e);
        top_edits.push((pds, pde, vec![]));

        let mut replace_end = if_e;
        if let Some(exit_lbl) = exit_label_opt {
            // Check if `exit_lbl:` immediately follows `if_e` and is not jumped to elsewhere.
            let exit_def_re = re(&format!(r"^\s*{}:\s*\n?", regex_escape(&exit_lbl)));
            if let Some(em) = finditer(&exit_def_re, &clean[if_e..body_e], 0, body_e - if_e).first() {
                if em[0].unwrap() == 0 {
                    let all_exit = words(clean, &exit_lbl);
                    // Only the goto inside `if_s..if_e` and this label definition.
                    if all_exit.len() == 2 {
                        replace_end = if_e + em[1].unwrap();
                    }
                }
            }
        }
        top_edits.push((if_s, replace_end, cs(&for_loop)));
        top_edits.sort_by_key(|(s, _, _)| *s);
        if top_edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        out.push(edit(source, &top_edits));
    }

    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |t: Text| {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    };

    for t in rewrite(source, name) {
        push(t);
    }

    // Try with `do { } while (0)` fences opened and/or `__base_*` pointer aliases inlined.
    let unfenced = unfence(source, name);
    let base_inlined = inline_base_aliases(source, name);
    let both = unfenced
        .as_deref()
        .and_then(|u| inline_base_aliases(u, name));

    for cleaned in [unfenced, base_inlined, both].into_iter().flatten() {
        for t in rewrite(&cleaned, name) {
            push(t);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_cursor_goto_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED_RANGE_CHECK: &str = "\
extern s32 gMemBlockCount;
extern s32 gMemBlockRanges;

s32 func_8022B2F4(u32 arg0, s32 arg1) {
    s32 *var_a3;
    s32 var_v1;
    u32 temp_a1;
    u32 temp_v0;
    s32 *__base_D_80275E70;

    __base_D_80275E70 = &gMemBlockCount;

    temp_v0 = arg0;/*__repair_loop_weight*/do { temp_v0 += arg1;} while (0);
    if ((*__base_D_80275E70) > 0) {
        var_v1 = 0;
        var_a3 = &gMemBlockRanges;
loop_2:
        temp_a1 = (*(u32 *)((char *)(var_a3) + 0));
        if ((temp_v0 >= temp_a1) && (temp_v0 < (u32) (*(u32 *)((char *)(var_a3) + 4)))) {
            return 0;
        }
        var_v1 += 1;
        if ((arg0 >= temp_a1) && (arg0 < (u32) (*(u32 *)((char *)(var_a3) + 4)))) {
            return 0;
        }
        var_a3 += 2;
        if (var_v1 >= (*__base_D_80275E70)) {
            goto __shared_return_1;
        }
        goto loop_2;
    }
    __shared_return_1:
    return 1;
}
";

    #[test]
    fn rewrites_guarded_goto_record_walk_with_scaffolding() {
        let v = variants(&cs(SAVED_RANGE_CHECK), &cs("func_8022B2F4"));
        assert!(!v.is_empty(), "expected at least one variant");
        let out: String = v.last().unwrap().1.iter().collect();
        assert!(out.contains("typedef struct {"), "{out}");
        assert!(out.contains("u32 f0;"), "{out}");
        assert!(out.contains("u32 f4;"), "{out}");
        assert!(out.contains("for (var_v1 = 0; var_v1 < gMemBlockCount; var_v1++) {"), "{out}");
        assert!(
            out.contains("((__repair_rec_gMemBlockRanges *)&gMemBlockRanges)[var_v1].f0"),
            "{out}"
        );
        assert!(
            out.contains("((__repair_rec_gMemBlockRanges *)&gMemBlockRanges)[var_v1].f4"),
            "{out}"
        );
        assert!(!out.contains("var_a3"), "{out}");
        assert!(!out.contains("__base_D_80275E70"), "{out}");
        assert!(!out.contains("while (0)"), "{out}");
        assert!(!out.contains("__shared_return_1"), "{out}");
    }

    #[test]
    fn rewrites_plain_do_while_with_padding() {
        let src = "\
extern s32 gCount;
extern u8 gTable[];

s32 check_tbl(u32 x) {
    u8 *p;
    s32 i;

    if (gCount > 0) {
        i = 0;
        p = gTable;
        do {
            if (*(u32 *)((char *)p + 4) == x) {
                return 1;
            }
            i++;
            p += 12;
        } while (i < gCount);
    }
    return 0;
}
";
        let v = variants(&cs(src), &cs("check_tbl"));
        assert_eq!(v.len(), 1);
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("u8 _pad_0[4];"), "{out}");
        assert!(out.contains("u32 f4;"), "{out}");
        assert!(out.contains("u8 _pad_8[4];"), "{out}");
        assert!(out.contains("for (i = 0; i < gCount; i++) {"), "{out}");
        assert!(out.contains("((__repair_rec_gTable *)gTable)[i].f4 == x"), "{out}");
    }

    #[test]
    fn skips_when_counter_is_read_in_loop_body() {
        let src = "\
extern s32 gCount;
extern s32 gTable;

s32 f(u32 x) {
    s32 *p;
    s32 i;

    if (gCount > 0) {
        i = 0;
        p = &gTable;
loop_1:
        if (*(u32 *)((char *)p + 0) == x) {
            return i;
        }
        i += 1;
        p += 2;
        if (i < gCount) {
            goto loop_1;
        }
    }
    return -1;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn skips_scalar_single_field_same_size_as_stride() {
        let src = "\
extern s32 gCount;
extern s32 gTable;

s32 f(u32 x) {
    s32 *p;
    s32 i;

    if (gCount > 0) {
        i = 0;
        p = &gTable;
        do {
            if (*(u32 *)((char *)p + 0) == x) {
                return 1;
            }
            i += 1;
            p += 1;
        } while (i < gCount);
    }
    return 0;
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
