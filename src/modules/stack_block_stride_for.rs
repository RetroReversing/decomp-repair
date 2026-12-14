//! Rust-only repair: rewrite a strided pointer-walk loop over a stack-copied `Blk` struct into a
//! typed element-array `Blk` and an indexed `for (i = 0; i < N; i++)` loop.
//!
//! When a function copies a fixed-size block onto the stack (`sp = D_...;`) and walks it with a
//! byte-strided pointer (`var_s0 = (u8 *)&sp; do { f(..., var_s0); var_s0 += 0x18; } while (var_s0 != end);`
//! or the backward-`goto` equivalent), m2c and earlier repairs often keep separate `end` and cursor
//! locals (plus an `arg0_in` -> `arg0` parameter copy). Under IDO 5.3 `-O2`, every declared scalar
//! local reserves a 4-byte stack slot above the block, inflating the frame by 8 bytes (e.g. `0x170`
//! vs `0x168`) or shifting the block's `$sp` offset by 4 bytes (`sp+0x30` vs `sp+0x2c`).
//!
//! Retyping `typedef struct { s32 w[SIZE / 4]; } Blk;` as an array of `SIZE / STRIDE` elements of
//! size `STRIDE` and rewriting the walk to `for (i = 0; i < COUNT; i++)` eliminates the `end` and
//! cursor locals (leaving only the single `s32 i;` counter), lets IDO strength-reduce the loop into
//! the exact `addiu $s0, $sp, ...` / `addiu $s2, $sp, ...` / `bnel` form, and emits both declaration
//! orders (`s32 i;` before and after `Blk sp;`) so the block lands at the target's exact `$sp`
//! offset.
//!
//! Measured on an N64 game's 53-instruction routine (`ido-5.3 -O2 -mips2 -G 0 -non_shared
//! -Xcpluscomm -Wab,-r4300_mul`): the saved best went 2 -> 0 (byte-identical) in one child.

use super::csource::find;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stack_block_stride_for";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 122,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LITERAL: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

fn parse_usize(text: &str) -> Option<usize> {
    let t = text.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn parse_array_bytes(elem_type: &str, count_expr: &str) -> Option<usize> {
    let elem_size = match elem_type.trim() {
        "s32" | "u32" | "int" | "f32" => 4usize,
        "s16" | "u16" | "short" => 2usize,
        "s8" | "u8" | "char" => 1usize,
        _ => return None,
    };
    let expr = count_expr.trim();
    if let Some((lhs, rhs)) = expr.split_once('/') {
        let num = parse_usize(lhs)?;
        let den = parse_usize(rhs)?;
        if den == 0 || num % den != 0 {
            return None;
        }
        return Some((num / den) * elem_size);
    }
    Some(parse_usize(expr)? * elem_size)
}

fn fresh_counter(body: &str) -> String {
    for cand in ["i", "idx", "k", "__idx"] {
        if re(&format!(r"\b{cand}\b")).find_all(&cs(body)).is_empty() {
            return cand.to_string();
        }
    }
    "__stride_i".to_string()
}

fn replace_ident(text: &str, from: &str, to: &str) -> String {
    let chars = cs(text);
    let pat = re(&format!(r"\b{from}\b"));
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    for hit in finditer(&pat, &chars, 0, chars.len()) {
        let (s, e) = span(&hit, 0);
        out.extend(&chars[pos..s]);
        out.push_str(to);
        pos = e;
    }
    out.extend(&chars[pos..]);
    out
}

fn ident_count(text: &str, ident: &str) -> usize {
    re(&format!(r"\b{ident}\b")).find_all(&cs(text)).len()
}

/// Remove a trivial parameter-copy alias `T *p_in` -> `T *p; ... p = p_in;` when `p_in` is only
/// used in the signature and that single assignment.
fn unwrap_param_copy(func_text: &str) -> Option<String> {
    let brace = func_text.find('{')?;
    let sig = &func_text[..brace];
    let body = &func_text[brace..];
    let copy_re = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\n"
    ));
    let body_cs = cs(body);
    for hit in finditer(&copy_re, &body_cs, 0, body_cs.len()) {
        let dst: String = group(&body_cs, &hit, 1).iter().collect();
        let src: String = group(&body_cs, &hit, 2).iter().collect();
        if dst == src {
            continue;
        }
        // `src` must appear in the parameter list and only once in the body (in `dst = src;`).
        if ident_count(sig, &src) != 1 || ident_count(body, &src) != 1 {
            continue;
        }
        // `dst` must have a simple local pointer/scalar declaration at the top of the body.
        let decl_re = re_m(&format!(
            r"^[ \t]*[A-Za-z_][A-Za-z0-9_ \t*]*\b{dst}[ \t]*;[ \t]*\n"
        ));
        let Some(decl_hit) = decl_re.search(&body_cs, 0) else {
            continue;
        };
        let (ds, de) = span(&decl_hit, 0);
        let (cs_s, cs_e) = span(&hit, 0);
        if de > cs_s {
            continue;
        }
        let new_sig = replace_ident(sig, &src, &dst);
        let mut new_body = String::with_capacity(body.len());
        new_body.extend(&body_cs[..ds]);
        new_body.extend(&body_cs[de..cs_s]);
        new_body.extend(&body_cs[cs_e..]);
        return Some(format!("{new_sig}{new_body}"));
    }
    None
}

struct LoopMatch {
    /// Span within `body` from `<ptr> = (u8 *)&<blk>;` through the end of the loop.
    start: usize,
    end: usize,
    indent: String,
    ptr: String,
    stride: usize,
    inner_body: String,
    end_expr: String,
}

fn find_stride_loop(body: &[char], blk: &str) -> Option<LoopMatch> {
    let init_pat = format!(
        r"(^[ \t]*)({IDENT})[ \t]*=[ \t]*(?:\([ \t]*(?:u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{blk}[ \t]*;[ \t]*\n"
    );
    // Form 1: backward goto loop: `label: { <body> <ptr> += <stride>; } if (<ptr> != <end>) goto label;`
    let goto_re = re_m(&format!(
        r"{init_pat}[ \t]*({IDENT})[ \t]*:[ \t]*\{{[ \t]*\n([\s\S]*?)^[ \t]*\2[ \t]*\+=[ \t]*({LITERAL})[ \t]*;[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*if[ \t]*\([ \t]*\2[ \t]*(?:!=|<)[ \t]*(.+?)[ \t]*\)[ \t]*goto[ \t]+\3[ \t]*;[ \t]*\n"
    ));
    if let Some(hit) = goto_re.search(body, 0) {
        let g = |i| group(body, &hit, i).iter().collect::<String>();
        let (s, e) = span(&hit, 0);
        let stride = parse_usize(&g(5))?;
        return Some(LoopMatch {
            start: s,
            end: e,
            indent: g(1),
            ptr: g(2),
            stride,
            inner_body: g(4),
            end_expr: g(6).trim().to_string(),
        });
    }
    // Form 2: `do { <body> <ptr> += <stride>; } while (<ptr> != <end>);`
    let do_re = re_m(&format!(
        r"{init_pat}[ \t]*do[ \t]*\{{[ \t]*\n([\s\S]*?)^[ \t]*\2[ \t]*\+=[ \t]*({LITERAL})[ \t]*;[ \t]*\n[ \t]*\}}[ \t]*while[ \t]*\([ \t]*\2[ \t]*(?:!=|<)[ \t]*(.+?)[ \t]*\)[ \t]*;[ \t]*\n"
    ));
    if let Some(hit) = do_re.search(body, 0) {
        let g = |i| group(body, &hit, i).iter().collect::<String>();
        let (s, e) = span(&hit, 0);
        let stride = parse_usize(&g(4))?;
        return Some(LoopMatch {
            start: s,
            end: e,
            indent: g(1),
            ptr: g(2),
            stride,
            inner_body: g(3),
            end_expr: g(5).trim().to_string(),
        });
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((func_start, _)) = find(source, name) else {
        return vec![];
    };
    let preamble = &source[..func_start];
    let closing = part.end.saturating_sub(1);
    let body = part.body();
    let body_str: String = body.iter().collect();

    // Find `typedef struct { <T> <f>[<expr>]; } <Type>;` in the preamble.
    let td_re = re_m(&format!(
        r"^[ \t]*typedef[ \t]+struct[ \t]*\{{[ \t]*(s32|u32|int|f32|s16|u16|short|s8|u8|char)[ \t]+{IDENT}[ \t]*\[([^\]]+)\][ \t]*;[ \t]*\}}[ \t]*({IDENT})[ \t]*;[ \t]*\n"
    ));

    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |text: String| {
        if seen.insert(text.clone()) {
            out.push((cs(FAMILY), cs(&text)));
        }
    };

    for td_hit in finditer(&td_re, preamble, 0, preamble.len()) {
        let elem_t: String = group(preamble, &td_hit, 1).iter().collect();
        let count_expr: String = group(preamble, &td_hit, 2).iter().collect();
        let blk_type: String = group(preamble, &td_hit, 3).iter().collect();
        let Some(total_bytes) = parse_array_bytes(&elem_t, &count_expr) else {
            continue;
        };
        if total_bytes < 8 {
            continue;
        }

        // Find `<Type> <blk>;` declaration in function body.
        let blk_decl_re = re_m(&format!(
            r"^([ \t]*){blk_type}[ \t]+({IDENT})[ \t]*;[ \t]*\n"
        ));
        let Some(blk_hit) = blk_decl_re.search(body, 0) else {
            continue;
        };
        let blk_indent: String = group(body, &blk_hit, 1).iter().collect();
        let blk_var: String = group(body, &blk_hit, 2).iter().collect();
        let (blk_ds, blk_de) = span(&blk_hit, 0);

        let Some(lm) = find_stride_loop(body, &blk_var) else {
            continue;
        };
        if lm.stride < 4 || lm.stride % 4 != 0 || total_bytes % lm.stride != 0 {
            continue;
        }
        let count = total_bytes / lm.stride;
        if count < 2 {
            continue;
        }

        // Verify `ptr` is declared locally and not referenced outside decl + loop.
        let ptr_decl_re = re_m(&format!(
            r"^[ \t]*[A-Za-z_][A-Za-z0-9_ \t*]*\b{}[ \t]*;[ \t]*\n",
            lm.ptr
        ));
        let Some(ptr_decl_hit) = ptr_decl_re.search(body, 0) else {
            continue;
        };
        let (pds, pde) = span(&ptr_decl_hit, 0);
        if pde > lm.start {
            continue;
        }
        let outside_ptr = {
            let mut tmp = String::new();
            tmp.extend(&body[..pds]);
            tmp.extend(&body[pde..lm.start]);
            tmp.extend(&body[lm.end..]);
            ident_count(&tmp, &lm.ptr)
        };
        if outside_ptr != 0 {
            continue;
        }

        // Resolve end_expr: either inline `(u8 *)&blk + total_bytes` or a dedicated local `end_var`.
        let mut remove_spans: Vec<(usize, usize)> = vec![(pds, pde)];
        let inline_end_re = re(&format!(
            r"^(?:\([ \t]*(?:u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{blk_var}[ \t]*\+[ \t]*({LITERAL})$"
        ));
        let end_cs = cs(&lm.end_expr);
        if let Some(ihit) = inline_end_re.search(&end_cs, 0) {
            let end_val: String = group(&end_cs, &ihit, 1).iter().collect();
            if parse_usize(&end_val) != Some(total_bytes) {
                continue;
            }
        } else if re(&format!(r"^{IDENT}$")).search(&end_cs, 0).is_some() {
            let end_var = &lm.end_expr;
            let end_decl_re = re_m(&format!(
                r"^[ \t]*[A-Za-z_][A-Za-z0-9_ \t*]*\b{end_var}[ \t]*;[ \t]*\n"
            ));
            let Some(ed_hit) = end_decl_re.search(body, 0) else {
                continue;
            };
            let (eds, ede) = span(&ed_hit, 0);
            // Match either two-line `end = (u8 *)&blk; end += SIZE;` or one-line `end = (u8 *)&blk + SIZE;`.
            let end_init_two = re_m(&format!(
                r"^[ \t]*{end_var}[ \t]*=[ \t]*(?:\([ \t]*(?:u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{blk_var}[ \t]*;[ \t]*\n[ \t]*{end_var}[ \t]*\+=[ \t]*({LITERAL})[ \t]*;[ \t]*\n"
            ));
            let end_init_one = re_m(&format!(
                r"^[ \t]*{end_var}[ \t]*=[ \t]*(?:\([ \t]*(?:u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?&[ \t]*{blk_var}[ \t]*\+[ \t]*({LITERAL})[ \t]*;[ \t]*\n"
            ));
            let (eis, eie, end_val) = if let Some(h) = end_init_two.search(body, 0) {
                let (s, e) = span(&h, 0);
                (s, e, group(body, &h, 1).iter().collect::<String>())
            } else if let Some(h) = end_init_one.search(body, 0) {
                let (s, e) = span(&h, 0);
                (s, e, group(body, &h, 1).iter().collect::<String>())
            } else {
                continue;
            };
            if parse_usize(&end_val) != Some(total_bytes) || eie > lm.start {
                continue;
            }
            // Ensure `end_var` is not used outside its decl, init, and the loop condition.
            let mut rem = vec![(eds, ede), (eis, eie), (lm.start, lm.end)];
            rem.sort();
            let mut rest = String::new();
            let mut cur = 0usize;
            for (rs, re_) in rem {
                if rs > cur {
                    rest.extend(&body[cur..rs]);
                }
                cur = cur.max(re_);
            }
            rest.extend(&body[cur..]);
            if ident_count(&rest, end_var) != 0 {
                continue;
            }
            remove_spans.push((eds, ede));
            remove_spans.push((eis, eie));
        } else {
            continue;
        }

        let idx = fresh_counter(&body_str);
        let rewritten_inner = replace_ident(&lm.inner_body, &lm.ptr, &format!("&{blk_var}.e[{idx}]"));
        let for_loop = format!(
            "{}for ({idx} = 0; {idx} < {count}; {idx}++) {{\n{}{}}}\n",
            lm.indent, rewritten_inner, lm.indent
        );

        let elem_type_name = format!("{blk_type}Elem");
        let new_typedef = format!(
            "typedef struct {{ s32 w[{}]; }} {elem_type_name};\ntypedef struct {{ {elem_type_name} e[{count}]; }} {blk_type};\n",
            lm.stride / 4
        );
        let (tds, tde) = span(&td_hit, 0);
        let mut new_preamble = String::with_capacity(preamble.len() + 64);
        new_preamble.extend(&preamble[..tds]);
        new_preamble.push_str(&new_typedef);
        new_preamble.extend(&preamble[tde..]);

        let sig_and_open: String = source[func_start..part.opening + 1].iter().collect();
        let tail: String = source[closing..].iter().collect();

        // Emit both `s32 i;` before `Blk sp;` and after `Blk sp;`.
        for before_blk in [true, false] {
            let mut edits: Vec<(usize, usize, String)> = remove_spans
                .iter()
                .map(|&(s, e)| (s, e, String::new()))
                .collect();
            edits.push((lm.start, lm.end, for_loop.clone()));
            let insert_pos = if before_blk { blk_ds } else { blk_de };
            edits.push((
                insert_pos,
                insert_pos,
                format!("{blk_indent}s32 {idx};\n"),
            ));
            edits.sort_by_key(|(s, e, _)| (*s, *e));

            // Rebuild body from non-overlapping edits.
            let mut new_body = String::with_capacity(body.len());
            let mut pos = 0usize;
            let mut ok = true;
            for (es, ee, rep) in edits {
                if es < pos {
                    ok = false;
                    break;
                }
                new_body.extend(&body[pos..es]);
                new_body.push_str(&rep);
                pos = ee;
            }
            if !ok {
                continue;
            }
            new_body.extend(&body[pos..]);

            let func_with_close = format!("{sig_and_open}{new_body}}}");
            let suffix: String = source[part.end..].iter().collect();
            if let Some(unwrapped) = unwrap_param_copy(&func_with_close) {
                push(format!("{new_preamble}{unwrapped}{suffix}"));
            }
            push(format!("{new_preamble}{sig_and_open}{new_body}{tail}"));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_block_stride_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOTO_SRC: &str = "\
typedef struct { s32 w[0x138 / 4]; } Blk;
extern Blk D_80323E64;
void helper(s32, void *);

void func_test(u8 *arg0_in) {
  u8 * arg0;
    u8 *end;
    u8 *var_s0;
    Blk sp2C;
  arg0 = arg0_in;

    sp2C = D_80323E64;
    end = (u8 *)&sp2C;
    end += 0x138;
    var_s0 = (u8 *)&sp2C;
    __repair_rows: {
        helper(*(s32 *)(arg0 + 0x124), var_s0);
        var_s0 += 0x18;
    }
if (var_s0 != end) goto __repair_rows;
}
";

    const DO_WHILE_SRC: &str = "\
typedef struct { s32 w[0x60 / 4]; } Blk;
extern Blk D_80001000;
void helper(void *);

void func_do(void) {
    u8 *p;
    Blk buf;

    buf = D_80001000;
    p = (u8 *)&buf;
    do {
        helper(p);
        p += 0x18;
    } while (p != (u8 *)&buf + 0x60);
}
";

    #[test]
    fn rewrites_goto_stride_loop_and_unwraps_param_copy() {
        let v = variants(&cs(GOTO_SRC), &cs("func_test"));
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(
            texts.iter().any(|t| {
                t.contains("typedef struct { s32 w[6]; } BlkElem;")
                    && t.contains("typedef struct { BlkElem e[13]; } Blk;")
                    && t.contains("void func_test(u8 *arg0) {")
                    && t.contains("    s32 i;\n    Blk sp2C;")
                    && t.contains("for (i = 0; i < 13; i++) {\n        helper(*(s32 *)(arg0 + 0x124), &sp2C.e[i]);\n    }")
                    && !t.contains("arg0_in")
                    && !t.contains("var_s0")
                    && !t.contains("end")
            }),
            "unexpected variants: {texts:#?}"
        );
    }

    #[test]
    fn rewrites_do_while_inline_end() {
        let v = variants(&cs(DO_WHILE_SRC), &cs("func_do"));
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(
            texts.iter().any(|t| {
                t.contains("typedef struct { s32 w[6]; } BlkElem;")
                    && t.contains("typedef struct { BlkElem e[4]; } Blk;")
                    && t.contains("for (i = 0; i < 4; i++) {\n        helper(&buf.e[i]);\n    }")
            }),
            "unexpected variants: {texts:#?}"
        );
    }

    #[test]
    fn declines_when_stride_does_not_divide_size() {
        let bad = DO_WHILE_SRC.replace("0x18", "0x14");
        assert!(variants(&cs(&bad), &cs("func_do")).is_empty());
    }
}
