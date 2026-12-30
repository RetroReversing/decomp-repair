//! Wrap a narrow (`u8`/`s8`/`u16`/`s16`) parameter in a by-value struct so
//! big-endian MIPS O32 reads it from offset 0 of its word home (`0x44($sp)`)
//! instead of offset +2/+3 (`0x46`/`0x47($sp)`), and optionally hoist an
//! extern pointer base into a local `void *` (dropping unused `pad` locals)
//! so IDO allocates the pointer in `$v0` instead of `$t0`.
//!
//! Proven on `aero-fighters-assaul` `func_8028DBE8` (`ido-7.1 -O2`, 16 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

const FAMILY: &str = "struct_by_value_narrow_param";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn line_start(buf: &[char], idx: usize) -> usize {
    let mut i = idx;
    while i > 0 && buf[i - 1] != '\n' {
        i -= 1;
    }
    i
}

fn line_indent(buf: &[char], start: usize) -> String {
    let mut i = start;
    while i < buf.len() && (buf[i] == ' ' || buf[i] == '\t') {
        i += 1;
    }
    to_string(&buf[start..i])
}

/// Find the start of the function definition line (including return type).
fn func_def_line_start(clean: &[char], name: &[char], opening: usize) -> Option<usize> {
    let name_str = to_string(name);
    let prefix = to_string(&clean[..opening]);
    let pos = prefix.rfind(&name_str)?;
    Some(line_start(clean, pos))
}

/// Build edits to wrap narrow parameter `param` of type `ty` in a by-value struct.
fn wrap_narrow_param_edits(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
    ty_start: usize,
    ty_end: usize,
    ty: &str,
    param: &str,
) -> Option<Vec<Edit>> {
    if clean[ty_start..ty_end] != source[ty_start..ty_end] {
        return None;
    }
    let body = &clean[opening..end];
    // Reject if address-taken or assigned to.
    let addr_pat = re(&format!(r"(?&)\s*{param}\b"));
    if addr_pat.search(body, 0).is_some() {
        return None;
    }
    let assign_pat = re(&format!(r"\b{param}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)"));
    if assign_pat.search(body, 0).is_some() {
        return None;
    }
    let use_pat = re(&format!(r"\b{param}\b"));
    let mut use_edits: Vec<Edit> = Vec::new();
    for m in finditer(&use_pat, clean, opening + 1, end) {
        let (u0, u1) = span(&m, 0);
        // Skip member accesses like `.param` or `->param`.
        let mut prev = u0;
        while prev > opening && (clean[prev - 1] == ' ' || clean[prev - 1] == '\t') {
            prev -= 1;
        }
        if prev > opening && clean[prev - 1] == '.' {
            continue;
        }
        if prev >= opening + 2 && clean[prev - 2] == '-' && clean[prev - 1] == '>' {
            continue;
        }
        if clean[u0..u1] != source[u0..u1] {
            return None;
        }
        use_edits.push((u0, u1, cs(&format!("{param}.v"))));
    }
    if use_edits.is_empty() {
        return None;
    }
    let struct_name = format!("__repair_sbv_{param}");
    let typedef_decl = format!("typedef struct {{ {ty} v; }} {struct_name};\n");
    let mut edits = Vec::with_capacity(use_edits.len() + 2);
    edits.push((def_start, def_start, cs(&typedef_decl)));
    edits.push((ty_start, ty_end, cs(&struct_name)));
    edits.extend(use_edits);
    Some(edits)
}

/// Find an unused `pad` array local declaration (e.g. `s32 pad[2];`) and return its line removal edit.
fn unused_pad_removal_edit(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
) -> Option<Edit> {
    let pad_decl = re_m(r"^[ \t]*(?:s32|u32|s16|u16|s8|u8|int|char)[ \t]+(pad\w*)[ \t]*\[[ \t]*\d+[ \t]*\][ \t]*;[ \t]*\r?\n");
    for m in finditer(&pad_decl, clean, opening + 1, end) {
        let (l0, l1) = span(&m, 0);
        let pad_name = to_string(group(clean, &m, 1));
        if clean[l0..l1] != source[l0..l1] {
            continue;
        }
        let occ = re(&format!(r"\b{pad_name}\b")).find_all(&clean[opening..end]).len();
        if occ == 1 {
            return Some((l0, l1, vec![]));
        }
    }
    None
}

/// Find an extern pointer dereference `*(T *)((s8|u8|char *)EXT + OFF)` inside a declaration
/// or statement and build edits to hoist `void *__repair_gp = EXT;` immediately before it.
fn hoist_extern_ptr_edits(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
    def_start: usize,
) -> Vec<Vec<Edit>> {
    let extern_ptr_pat = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?:void|s8|u8|char|s32|u32|f32)[ \t]*\*[ \t]*({IDENT})[ \t]*;"
    ));
    let mut extern_ptrs: Vec<String> = Vec::new();
    for m in finditer(&extern_ptr_pat, clean, 0, def_start) {
        let sym = to_string(group(clean, &m, 1));
        if !extern_ptrs.contains(&sym) {
            extern_ptrs.push(sym);
        }
    }
    let mut out = Vec::new();
    for sym in extern_ptrs {
        // Match `((s8 *)SYM + ...)` or `((u8 *)SYM + ...)` or `((char *)SYM + ...)`
        let deref_pat = re(&format!(
            r"\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({sym})\s*\+"
        ));
        for m in finditer(&deref_pat, clean, opening + 1, end) {
            let (s0, s1) = span(&m, 1);
            if clean[s0..s1] != source[s0..s1] {
                continue;
            }
            let ls = line_start(clean, s0);
            let indent = line_indent(clean, ls);
            let hoist = format!("{indent}void *__repair_gp = {sym};\n");
            out.push(vec![(ls, ls, cs(&hoist)), (s0, s1, cs("__repair_gp"))]);
            if out.len() >= 3 {
                return out;
            }
        }
    }
    out
}

fn non_overlapping(edits: &[Edit]) -> bool {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.0, e.1));
    for w in sorted.windows(2) {
        if w[0].1 > w[1].0 {
            return false;
        }
    }
    true
}

/// Whether the listing reads argument `index` from the top of its word, as a struct passed by value arrives: loaded
/// from offset 0 of its home on the stack, or shifted down out of its register with nothing having shifted it up.
fn read_from_the_top(asm: &str, index: usize) -> bool {
    let frame = re(r"\baddiu\s+\$sp,\s*\$sp,\s*-(0x[0-9A-Fa-f]+|\d+)");
    let chars = cs(asm);
    let size = frame.search(&chars, 0).map_or(Some(0), |m| {
        let n = to_string(group(&chars, &m, 1));
        n.strip_prefix("0x").map_or_else(|| n.parse().ok(), |h| usize::from_str_radix(h, 16).ok())
    });
    let Some(home) = size.map(|f| f + 4 * index) else { return false };
    let load = re(&format!(r"\bl[bh]u?\s+\$\w+,\s*(?:0x{home:X}|0x{home:x}|{home})\s*\(\$sp\)"));
    let down = re(&format!(r"\bsr[al]\s+\$\w+,\s*\$a{index},\s*(?:0x10|0x18|16|24)\b"));
    let up = re(&format!(r"\bsll\s+\$a{index},\s*\$\w+,\s*(?:0x10|0x18|16|24)\b"));
    load.search(&chars, 0).is_some() || down.search(&chars, 0).is_some() && up.search(&chars, 0).is_none()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let asm = to_string(asm);
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(def_start) = func_def_line_start(clean, name, part.opening) else {
        return vec![];
    };

    // Locate the parameter list `(...)` right before `part.opening`.
    let Some(lparen_rel) = clean[def_start..part.opening].iter().position(|&c| c == '(') else {
        return vec![];
    };
    let lparen = def_start + lparen_rel;
    let Some(rparen_rel) = clean[lparen..part.opening].iter().rposition(|&c| c == ')') else {
        return vec![];
    };
    let rparen = lparen + rparen_rel;

    let param_pat = re(&format!(
        r"(?:^|[(,]\s*)(u8|s8|u16|s16)\s+({IDENT})\s*(?=[,)])"
    ));

    let mut param_edit_sets: Vec<Vec<Edit>> = Vec::new();
    for m in finditer(&param_pat, clean, lparen, rparen + 1) {
        let (t0, t1) = span(&m, 1);
        let ty = to_string(&clean[t0..t1]);
        let param = to_string(group(clean, &m, 2));
        // the struct moves where the value is read from, so the listing has to read it there
        let index = clean[lparen + 1..t0].iter().filter(|&&c| c == ',').count();
        if !read_from_the_top(&asm, index) {
            continue;
        }
        if let Some(edits) = wrap_narrow_param_edits(
            source,
            clean,
            part.opening,
            part.end,
            def_start,
            t0,
            t1,
            &ty,
            &param,
        ) {
            param_edit_sets.push(edits);
            if param_edit_sets.len() >= 2 {
                break;
            }
        }
    }

    let hoist_sets = hoist_extern_ptr_edits(source, clean, part.opening, part.end, def_start);
    let pad_edit = unused_pad_removal_edit(source, clean, part.opening, part.end);

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();
    let mut push_edits = |mut edits: Vec<Edit>| {
        if out.len() >= 8 || !non_overlapping(&edits) {
            return;
        }
        edits.sort_by_key(|e| (e.0, e.1));
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Combined: narrow-param struct wrap + extern-ptr hoist (+ optional pad strip).
    for pe in &param_edit_sets {
        for he in &hoist_sets {
            if let Some(pad) = &pad_edit {
                let mut combined = pe.clone();
                combined.extend(he.iter().cloned());
                combined.push(pad.clone());
                push_edits(combined);
            }
            let mut combined = pe.clone();
            combined.extend(he.iter().cloned());
            push_edits(combined);
        }
    }

    // 2. Narrow-param struct wrap alone.
    for pe in &param_edit_sets {
        push_edits(pe.clone());
    }

    // 3. Extern-ptr hoist (+ optional pad strip) alone.
    for he in &hoist_sets {
        if let Some(pad) = &pad_edit {
            let mut combined = he.clone();
            combined.push(pad.clone());
            push_edits(combined);
        }
        push_edits(he.clone());
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_by_value_narrow_param.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_u8_param_and_hoists_extern_ptr_stripping_pad() {
        let src = cs(
            "extern void *D_8032AA74;\n\
void func_8028DBE8(void *arg0, s32 arg1, s32 arg2, u8 arg3) {\n\
    f32 sp34;\n\
    s32 pad[2];\n\
    switch (arg3) {\n\
    case 1:\n\
        break;\n\
    }\n\
    {\n\
        f32 f = *(f32 *)((s8 *)D_8032AA74 + 0x32A8);\n\
        callee(arg0, f);\n\
    }\n\
}\n",
        );
        let asm = cs("addiu $sp, $sp, -0x38\nlbu $t6, 0x44($sp)\n");
        let res = variants(&src, &cs("func_8028DBE8"), &asm);
        assert!(!res.is_empty(), "expected at least one variant");
        let combined = to_string(&res[0].1);
        assert!(combined.contains("typedef struct { u8 v; } __repair_sbv_arg3;"));
        assert!(combined.contains("__repair_sbv_arg3 arg3)"));
        assert!(combined.contains("switch (arg3.v)"));
        assert!(combined.contains("void *__repair_gp = D_8032AA74;"));
        assert!(combined.contains("*(f32 *)((s8 *)__repair_gp + 0x32A8)"));
        assert!(!combined.contains("s32 pad[2];"));
    }

    #[test]
    fn skips_assigned_or_address_taken_narrow_param() {
        let src = cs(
            "void func(u8 a, u8 b) {\n\
    a = 1;\n\
    use(&b);\n\
}\n",
        );
        let res = variants(&src, &cs("func"), &cs("sra $v0, $a0, 0x18\nsra $v1, $a1, 0x18\n"));
        assert!(res.is_empty());
    }

    #[test]
    fn leaves_a_parameter_the_listing_reads_from_the_bottom_of_its_word() {
        let src = cs("void func(s32 a, s16 b) {\n    use(b);\n}\n");
        let read = |asm: &str| variants(&src, &cs("func"), &cs(asm)).len();
        assert_eq!(read("addiu $sp, $sp, -0x18\nlh $t6, 0x1E($sp)\n"), 0);
        assert_eq!(read("sll $a1, $a1, 16\nsra $t6, $a1, 16\n"), 0);
        assert_eq!(read("addiu $sp, $sp, -0x18\nlh $t6, 0x1C($sp)\n"), 1);
        assert_eq!(read("sra $t6, $a1, 16\n"), 1);
        assert_eq!(read(""), 0);
    }
}
