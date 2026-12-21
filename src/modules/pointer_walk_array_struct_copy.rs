//! Rust-only repair: recover a struct assignment from a manual pointer-walk copy
//! loop into a local stack array (`src = SYM; dst = arr; do { dst[0] = src[0]; ...;
//! src += K; dst += K; } while (src != SYM + N);`).
//!
//! Under IDO 5.3 / 7.1 `-O2`, copying a constant/global block into a local stack
//! aggregate emits a 3-word-per-iteration pointer-walk loop (`addiu $t9, 0xc`,
//! `addiu $t8, 0xc`, `lw/sw` at `0/-8/-4`). When `m2c` or a previous rewrite
//! spells that copy as an explicit `do { dst[0] = src[0]; dst[1] = src[1];
//! dst[2] = src[2]; src += 3; dst += 3; } while (src != SYM + N);` loop with
//! local `src`/`dst` pointers, re-compiling emits a slower loop with an extra
//! instruction, different registers, and an 8-byte larger stack frame.
//!
//! Rewriting the array local into a single-member struct `typedef struct { T vals[N]; }`
//! and replacing the pointer-walk loop with `arr = *(CopyType *)SYM;` (and `arr[i]`
//! uses with `arr.vals[i]`), with both a top-of-frame declaration child (for IDO's
//! top-down frame layout) and an in-place declaration child, restores IDO's built-in
//! block-copy sequence (`512 -> 70` under `ido-7.1 -O2`, `512 -> 0` under `ido-5.3 -O2`
//! on `func_8029997C` in `aero-fighters-assaul`).
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_walk_array_struct_copy",
    families: &["pointer_walk_array_struct_copy"],
    needs: &["source", "name"],
    order: 65,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_walk_array_struct_copy";

const ELEM_TYPES: &[&str] = &[
    "s32",
    "u32",
    "f32",
    "s16",
    "u16",
    "s8",
    "u8",
    "int",
    "short",
    "char",
    "M2C_UNK",
    "M2C_UNK32",
];

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_uint(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<usize>().ok()
    }
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (idx, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn norm_ws(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Line info with char offsets (matching `view` / `edit` char-index coordinates).
#[derive(Clone, Debug)]
struct LineSpan {
    start: usize,
    end: usize, // includes trailing '\n' if present
    text: String,
}

fn split_lines_chars(chars: &[char], lo: usize, hi: usize) -> Vec<LineSpan> {
    let mut lines = Vec::new();
    let mut i = lo;
    while i < hi {
        let start = i;
        while i < hi && chars[i] != '\n' {
            i += 1;
        }
        if i < hi && chars[i] == '\n' {
            i += 1;
        }
        lines.push(LineSpan {
            start,
            end: i,
            text: to_string(&chars[start..i]),
        });
    }
    lines
}

#[derive(Clone, Debug)]
struct ArrayDecl {
    elem_type: String,
    name: String,
    count: usize,
    indent: String,
    start: usize,
    end: usize,
}

#[derive(Clone, Debug)]
struct PtrDecl {
    name: String,
    start: usize,
    end: usize,
}

fn parse_array_decl(line: &LineSpan) -> Option<ArrayDecl> {
    let raw = line.text.trim_end_matches(&['\r', '\n'][..]);
    let trimmed = raw.trim();
    let body = trimmed.strip_suffix(';')?.trim();
    let indent_len = raw.len() - raw.trim_start().len();
    let indent = raw[..indent_len].to_string();

    for &ty in ELEM_TYPES {
        let Some(rest) = body.strip_prefix(ty) else {
            continue;
        };
        if !rest.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let rest = rest.trim();
        let lb = rest.find('[')?;
        let rb = rest.find(']')?;
        if rb + 1 != rest.len() {
            return None;
        }
        let name = rest[..lb].trim();
        let count = parse_uint(&rest[lb + 1..rb])?;
        if is_ident(name) && count >= 2 {
            return Some(ArrayDecl {
                elem_type: ty.to_string(),
                name: name.to_string(),
                count,
                indent,
                start: line.start,
                end: line.end,
            });
        }
    }
    None
}

fn parse_ptr_decl(line: &LineSpan) -> Option<PtrDecl> {
    let trimmed = line.text.trim();
    let body = trimmed.strip_suffix(';')?.trim();
    for &ty in ELEM_TYPES {
        let Some(rest) = body.strip_prefix(ty) else {
            continue;
        };
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '*') {
            continue;
        }
        let rest = rest.trim();
        let Some(after_star) = rest.strip_prefix('*') else {
            continue;
        };
        let name = after_star.trim();
        if is_ident(name) {
            return Some(PtrDecl {
                name: name.to_string(),
                start: line.start,
                end: line.end,
            });
        }
    }
    None
}

fn parse_simple_assign(line: &str) -> Option<(String, String)> {
    let t = line.trim().strip_suffix(';')?.trim();
    let eq = t.find('=')?;
    if t[..eq].ends_with(|c| matches!(c, '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^'))
        || t[eq + 1..].starts_with('=')
    {
        return None;
    }
    let lhs = t[..eq].trim();
    let rhs = t[eq + 1..].trim();
    if is_ident(lhs) && !rhs.is_empty() {
        Some((lhs.to_string(), rhs.to_string()))
    } else {
        None
    }
}

fn parse_indexed_copy(line: &str) -> Option<(String, usize, String, usize)> {
    let t = line.trim().strip_suffix(';')?.trim();
    let eq = t.find('=')?;
    if t[eq + 1..].starts_with('=') {
        return None;
    }
    let lhs = t[..eq].trim();
    let rhs = t[eq + 1..].trim();
    let (dl, di) = parse_index_expr(lhs)?;
    let (sl, si) = parse_index_expr(rhs)?;
    Some((dl, di, sl, si))
}

fn parse_index_expr(expr: &str) -> Option<(String, usize)> {
    let e = strip_outer_parens(expr);
    let lb = e.find('[')?;
    let rb = e.rfind(']')?;
    if rb + 1 != e.len() {
        return None;
    }
    let base = e[..lb].trim();
    let idx = parse_uint(&e[lb + 1..rb])?;
    if is_ident(base) {
        Some((base.to_string(), idx))
    } else {
        None
    }
}

fn parse_ptr_step(line: &str) -> Option<(String, usize)> {
    let t = line.trim().strip_suffix(';')?.trim();
    if let Some((lhs, rhs)) = t.split_once("+=") {
        let var = lhs.trim();
        let step = parse_uint(rhs.trim())?;
        if is_ident(var) && step >= 1 {
            return Some((var.to_string(), step));
        }
    }
    None
}

fn parse_while_ne(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let rest = t.strip_prefix('}')?.trim();
    let rest = rest.strip_prefix("while")?.trim();
    let rest = rest.strip_suffix(';')?.trim();
    let cond = strip_outer_parens(rest);
    let (lhs, rhs) = cond.split_once("!=")?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if is_ident(lhs) && !rhs.is_empty() {
        Some((lhs.to_string(), rhs.to_string()))
    } else {
        None
    }
}

/// Check if `bound_expr` represents `base + count` or `&base[count]`.
fn matches_end_bound(bound_expr: &str, base_expr: &str, count: usize) -> bool {
    let b = strip_outer_parens(bound_expr);
    let base_norm = norm_ws(strip_outer_parens(base_expr));
    if let Some((lhs, rhs)) = b.rsplit_once('+') {
        if norm_ws(strip_outer_parens(lhs)) == base_norm && parse_uint(rhs) == Some(count) {
            return true;
        }
    }
    if let Some(after_amp) = b.strip_prefix('&') {
        let after_amp = after_amp.trim();
        if let Some(lb) = after_amp.find('[') {
            if let Some(rb) = after_amp.rfind(']') {
                if rb + 1 == after_amp.len()
                    && norm_ws(strip_outer_parens(&after_amp[..lb])) == base_norm
                    && parse_uint(&after_amp[lb + 1..rb]) == Some(count)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Check if `rhs` initializes a pointer to `arr` (either `arr` or `&arr[0]`).
fn matches_array_init(rhs: &str, arr: &str) -> bool {
    let r = norm_ws(strip_outer_parens(rhs));
    r == arr || r == format!("&{arr}[0]")
}

/// Count identifier occurrences of `ident` inside `chars[lo..hi]`.
fn count_ident_occurrences(chars: &[char], lo: usize, hi: usize, ident: &str) -> usize {
    let target: Vec<char> = ident.chars().collect();
    let n = target.len();
    if n == 0 || hi <= lo || hi - lo < n {
        return 0;
    }
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut count = 0;
    let mut i = lo;
    while i + n <= hi {
        if chars[i..i + n] == target[..] {
            let left_ok = i == lo || !is_id(chars[i - 1]);
            let right_ok = i + n == hi || !is_id(chars[i + n]);
            if left_ok && right_ok {
                count += 1;
                i += n;
                continue;
            }
        }
        i += 1;
    }
    count
}

/// Find all char-index ranges of `arr` in `chars[lo..hi]` that are NOT preceded by `.` or `->`
/// and NOT followed by `.`, returning `(start, end)` to rewrite `arr` -> `arr.vals`.
fn find_array_uses(chars: &[char], lo: usize, hi: usize, arr: &str) -> Vec<(usize, usize)> {
    let target: Vec<char> = arr.chars().collect();
    let n = target.len();
    if n == 0 || hi <= lo || hi - lo < n {
        return Vec::new();
    }
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = Vec::new();
    let mut i = lo;
    while i + n <= hi {
        if chars[i..i + n] == target[..] {
            let left_ok = i == lo || !is_id(chars[i - 1]);
            let right_ok = i + n == hi || !is_id(chars[i + n]);
            if left_ok && right_ok {
                // Check not member access on left (`.` or `->`) and not already `.vals` on right.
                let mut prev = i;
                while prev > lo && chars[prev - 1].is_whitespace() {
                    prev -= 1;
                }
                let member_left = prev > lo && chars[prev - 1] == '.'
                    || (prev >= lo + 2 && chars[prev - 2] == '-' && chars[prev - 1] == '>');
                let mut next = i + n;
                while next < hi && chars[next].is_whitespace() {
                    next += 1;
                }
                let member_right = next < hi && chars[next] == '.';
                if !member_left && !member_right {
                    out.push((i, i + n));
                }
                i += n;
                continue;
            }
        }
        i += 1;
    }
    out
}

#[derive(Clone, Debug)]
struct MatchSite {
    arr_decl: ArrayDecl,
    src_decl: PtrDecl,
    dst_decl: PtrDecl,
    first_decl_start: usize,
    loop_start: usize,
    loop_end: usize,
    loop_indent: String,
    src_expr: String,
}

fn find_sites(clean: &[char], opening: usize, end: usize) -> Vec<MatchSite> {
    let lines = split_lines_chars(clean, opening + 1, end);
    let mut arr_decls = Vec::new();
    let mut ptr_decls = Vec::new();
    let mut first_decl_start: Option<usize> = None;

    // Collect top-level declarations before the first non-declaration statement.
    for line in &lines {
        let t = line.text.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(ad) = parse_array_decl(line) {
            if first_decl_start.is_none() {
                first_decl_start = Some(line.start);
            }
            arr_decls.push(ad);
            continue;
        }
        if let Some(pd) = parse_ptr_decl(line) {
            if first_decl_start.is_none() {
                first_decl_start = Some(line.start);
            }
            ptr_decls.push(pd);
            continue;
        }
        // Check if this is another plain local declaration (so we keep scanning decls).
        let is_other_decl = t.ends_with(';')
            && !t.contains('=')
            && !t.contains('(')
            && !t.starts_with("return")
            && !t.starts_with("goto")
            && !t.starts_with("break")
            && !t.starts_with("continue");
        if is_other_decl {
            if first_decl_start.is_none() {
                first_decl_start = Some(line.start);
            }
            continue;
        }
        break;
    }

    let Some(first_decl_start) = first_decl_start else {
        return Vec::new();
    };
    if arr_decls.is_empty() || ptr_decls.len() < 2 {
        return Vec::new();
    }

    let mut sites = Vec::new();
    let mut i = 0;
    while i + 4 < lines.len() {
        let Some((lhs1, rhs1)) = parse_simple_assign(&lines[i].text) else {
            i += 1;
            continue;
        };
        let Some((lhs2, rhs2)) = parse_simple_assign(&lines[i + 1].text) else {
            i += 1;
            continue;
        };
        if lhs1 == lhs2 || lines[i + 2].text.trim() != "do {" {
            i += 1;
            continue;
        }

        // Determine which of (lhs1, rhs1) / (lhs2, rhs2) is dst (= arr) and src (= SYM).
        let mut matched_pair = None;
        for ad in &arr_decls {
            if matches_array_init(&rhs1, &ad.name) {
                matched_pair = Some((ad.clone(), lhs1.clone(), lhs2.clone(), rhs2.clone()));
                break;
            }
            if matches_array_init(&rhs2, &ad.name) {
                matched_pair = Some((ad.clone(), lhs2.clone(), lhs1.clone(), rhs1.clone()));
                break;
            }
        }
        let Some((arr_decl, dst_var, src_var, src_expr)) = matched_pair else {
            i += 1;
            continue;
        };
        let Some(src_decl) = ptr_decls.iter().find(|p| p.name == src_var).cloned() else {
            i += 1;
            continue;
        };
        let Some(dst_decl) = ptr_decls.iter().find(|p| p.name == dst_var).cloned() else {
            i += 1;
            continue;
        };

        // Parse consecutive indexed copies `dst[k] = src[k];` for k = 0..K-1.
        let mut j = i + 3;
        let mut k = 0usize;
        while j < lines.len() {
            if let Some((dl, di, sl, si)) = parse_indexed_copy(&lines[j].text) {
                if dl == dst_var && sl == src_var && di == k && si == k {
                    k += 1;
                    j += 1;
                    continue;
                }
            }
            break;
        }
        if k == 0 || arr_decl.count % k != 0 || j + 2 >= lines.len() {
            i += 1;
            continue;
        }

        // Parse the two pointer steps `src += k;` and `dst += k;` in either order.
        let Some((s1_var, s1_step)) = parse_ptr_step(&lines[j].text) else {
            i += 1;
            continue;
        };
        let Some((s2_var, s2_step)) = parse_ptr_step(&lines[j + 1].text) else {
            i += 1;
            continue;
        };
        let steps_ok = s1_step == k
            && s2_step == k
            && ((s1_var == src_var && s2_var == dst_var)
                || (s1_var == dst_var && s2_var == src_var));
        if !steps_ok {
            i += 1;
            continue;
        }

        // Parse `} while (src != SYM + N);` or `} while (dst != arr + N);`.
        let Some((cond_var, bound_expr)) = parse_while_ne(&lines[j + 2].text) else {
            i += 1;
            continue;
        };
        let cond_ok = (cond_var == src_var && matches_end_bound(&bound_expr, &src_expr, arr_decl.count))
            || (cond_var == dst_var && matches_end_bound(&bound_expr, &arr_decl.name, arr_decl.count));
        if !cond_ok {
            i += 1;
            continue;
        }

        let loop_start = lines[i].start;
        let loop_end = lines[j + 2].end;

        // Verify src_var and dst_var are not used outside their decls and this copy block.
        let outside_uses = |decl: &PtrDecl| -> usize {
            let before_decl = count_ident_occurrences(clean, opening + 1, decl.start, &decl.name);
            let between = count_ident_occurrences(clean, decl.end, loop_start, &decl.name);
            let after = count_ident_occurrences(clean, loop_end, end, &decl.name);
            before_decl + between + after
        };
        if outside_uses(&src_decl) != 0 || outside_uses(&dst_decl) != 0 {
            i += 1;
            continue;
        }

        let raw_first = lines[i].text.trim_end_matches(&['\r', '\n'][..]);
        let indent_len = raw_first.len() - raw_first.trim_start().len();
        let loop_indent = raw_first[..indent_len].to_string();

        sites.push(MatchSite {
            arr_decl,
            src_decl,
            dst_decl,
            first_decl_start,
            loop_start,
            loop_end,
            loop_indent,
            src_expr,
        });
        i = j + 3;
    }

    sites
}

fn build_child(
    source: &[char],
    clean: &[char],
    fn_start: usize,
    opening: usize,
    end: usize,
    site: &MatchSite,
    hoist_decl_first: bool,
) -> Vec<char> {
    let type_name = format!("__repair_copy_{}_{}", site.arr_decl.elem_type, site.arr_decl.count);
    let typedef_line = format!(
        "typedef struct {{ {} vals[{}]; }} {};\n",
        site.arr_decl.elem_type, site.arr_decl.count, type_name
    );

    let src_cast = if is_ident(site.src_expr.trim()) {
        format!("*({type_name} *){}", site.src_expr.trim())
    } else {
        format!("*({type_name} *)({})", site.src_expr.trim())
    };
    let copy_stmt = format!("{}{} = {src_cast};\n", site.loop_indent, site.arr_decl.name);
    let new_decl = format!("{}{type_name} {};\n", site.arr_decl.indent, site.arr_decl.name);

    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();

    // 1. Insert typedef before function if not already present.
    let src_str = to_string(source);
    if !src_str.contains(&typedef_line) {
        let insert_at = source[..fn_start.min(source.len())]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |p| p + 1);
        edits.push((insert_at, insert_at, cs(&typedef_line)));
    }

    // 2. Replace or hoist array declaration, and remove src/dst pointer declarations.
    if hoist_decl_first && site.first_decl_start < site.arr_decl.start {
        edits.push((site.first_decl_start, site.first_decl_start, cs(&new_decl)));
        edits.push((site.arr_decl.start, site.arr_decl.end, Vec::new()));
    } else {
        edits.push((site.arr_decl.start, site.arr_decl.end, cs(&new_decl)));
    }
    edits.push((site.src_decl.start, site.src_decl.end, Vec::new()));
    edits.push((site.dst_decl.start, site.dst_decl.end, Vec::new()));

    // 3. Replace the pointer-walk copy loop with struct assignment.
    edits.push((site.loop_start, site.loop_end, cs(&copy_stmt)));

    // 4. Rewrite remaining uses of `arr` (outside decl and loop) to `arr.vals`.
    let replacement = cs(&format!("{}.vals", site.arr_decl.name));
    for (u_start, u_end) in find_array_uses(clean, opening + 1, end, &site.arr_decl.name) {
        if (u_start >= site.arr_decl.start && u_end <= site.arr_decl.end)
            || (u_start >= site.loop_start && u_end <= site.loop_end)
        {
            continue;
        }
        edits.push((u_start, u_end, replacement.clone()));
    }

    // `edit` expects non-overlapping edits sorted by start; sort stably so insertions at the
    // same offset preserve order.
    edits.sort_by_key(|(s, e, _)| (*s, *e));
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(fn_span) = find(source, name) else {
        return Vec::new();
    };
    let Some(part) = view(source, name) else {
        return Vec::new();
    };
    let sites = find_sites(&part.clean, part.opening, part.end);
    if sites.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for site in &sites {
        // Prefer hoisting the struct declaration to the top of the frame first (IDO top-down layout),
        // then also offer keeping it at its original declaration line.
        for &hoist in &[true, false] {
            let child = build_child(source, &part.clean, fn_span.0, part.opening, part.end, site, hoist);
            if child != source && seen.insert(child.clone()) {
                out.push((cs(FAMILY), child));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_walk_array_struct_copy.variants" => {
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
    fn rewrites_three_word_pointer_walk_copy_into_struct_assign() {
        let src = cs(concat!(
            "extern s32 D_80324474[];\n",
            "void setObjectPosition(void *, s32, s32, s32);\n",
            "s32 func_8029997C(u8 *arg0) {\n",
            "    s32 var_s4;\n",
            "    s32 *src;\n",
            "    s32 sp74[9];\n",
            "    s32 *dst;\n",
            "    void *temp_s0;\n",
            "\n",
            "    src = D_80324474;\n",
            "    dst = sp74;\n",
            "    do {\n",
            "        dst[0] = src[0];\n",
            "        dst[1] = src[1];\n",
            "        dst[2] = src[2];\n",
            "        src += 3;\n",
            "        dst += 3;\n",
            "    } while (src != D_80324474 + 9);\n",
            "    setObjectPosition(arg0, sp74[var_s4 * 3], sp74[var_s4 * 3 + 1], sp74[var_s4 * 3 + 2]);\n",
            "    return 1;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_8029997C"));
        assert_eq!(res.len(), 2, "expected hoisted and in-place children");

        let hoisted = to_string(&res[0].1);
        assert!(
            hoisted.contains("typedef struct { s32 vals[9]; } __repair_copy_s32_9;\n"),
            "missing typedef:\n{hoisted}"
        );
        let decl_copy = hoisted.find("__repair_copy_s32_9 sp74;").unwrap();
        let decl_s4 = hoisted.find("s32 var_s4;").unwrap();
        assert!(decl_copy < decl_s4, "expected hoisted decl before var_s4:\n{hoisted}");
        assert!(!hoisted.contains("s32 *src;"), "src decl should be removed:\n{hoisted}");
        assert!(!hoisted.contains("s32 *dst;"), "dst decl should be removed:\n{hoisted}");
        assert!(
            hoisted.contains("    sp74 = *(__repair_copy_s32_9 *)D_80324474;\n"),
            "missing struct copy:\n{hoisted}"
        );
        assert!(
            hoisted.contains("setObjectPosition(arg0, sp74.vals[var_s4 * 3], sp74.vals[var_s4 * 3 + 1], sp74.vals[var_s4 * 3 + 2]);"),
            "missing .vals rewrite:\n{hoisted}"
        );

        let inplace = to_string(&res[1].1);
        let decl_copy2 = inplace.find("__repair_copy_s32_9 sp74;").unwrap();
        let decl_s4_2 = inplace.find("s32 var_s4;").unwrap();
        assert!(decl_copy2 > decl_s4_2, "expected in-place decl after var_s4:\n{inplace}");
    }

    #[test]
    fn skips_when_pointer_is_reused_after_loop() {
        let src = cs(
            "extern s32 D_80324474[];\n\
void use_ptr(s32 *);\n\
void f(void) {\n\
    s32 *src;\n\
    s32 *dst;\n\
    s32 buf[6];\n\
    src = D_80324474;\n\
    dst = buf;\n\
    do {\n\
        dst[0] = src[0];\n\
        dst[1] = src[1];\n\
        src += 2;\n\
        dst += 2;\n\
    } while (src != D_80324474 + 6);\n\
    use_ptr(dst);\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty(), "must not rewrite when dst is used outside the loop");
    }
}
