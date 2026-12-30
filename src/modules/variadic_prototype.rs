//! Rust-only repair: rewrite a fixed-parameter fake-varargs function into a true variadic
//! prototype `(T0 p0, ..., T_{k-1} p_{k-1}, ...)` and replace `&p_k` with `(&p_{k-1} + 1)`.
//!
//! Decompilers such as m2c emit four fixed parameters (`arg0, arg1, arg2, arg3`) when a
//! variadic function spills `$a0..$a3` into the caller's argument home area and walks the
//! stack starting at `&arg1` (or `&arg2`/`&arg3`). Under SGI IDO 5.3 / 7.1 `-O2`, a true
//! variadic prototype `(s32 arg0, ...)` allocates an extra 8 bytes of stack frame (`-0x30`
//! vs `-0x28`) and spills `$a0..$a3` at the shifted home offsets (`0x30..0x3C`); no unused
//! dummy local reproduces this frame size.
//!
//! Also offers a second variant that drops a single-assignment `home = &p_{k-1};` pointer
//! alias when every remaining use of `home` is `*home` (reduces `func_80231D58` in Aero
//! Fighters Assault from 87 -> 55 / 0 alongside the variadic callee argument).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "variadic_prototype",
    families: &["variadic_prototype"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "variadic_prototype";

fn find_param_parens(clean: &[char], opening: usize) -> Option<(usize, usize)> {
    let mut i = opening;
    while i > 0 {
        i -= 1;
        if !py_isspace(clean[i]) {
            if clean[i] != ')' {
                return None;
            }
            let rparen = i;
            let mut depth = 1usize;
            while i > 0 {
                i -= 1;
                match clean[i] {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some((i, rparen));
                        }
                    }
                    _ => {}
                }
            }
            return None;
        }
    }
    None
}

fn split_top_level_commas(chars: &[char]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let s: String = chars[start..i].iter().collect();
                parts.push(s.trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail: String = chars[start..].iter().collect();
    parts.push(tail.trim().to_string());
    parts
}

fn param_name(param: &str) -> Option<String> {
    let trimmed = param.trim();
    if trimmed.is_empty() || trimmed == "void" || trimmed == "..." {
        return None;
    }
    // Strip trailing array brackets like `arg0[]` or `arg0[4]`.
    let head = match trimmed.find('[') {
        Some(idx) => trimmed[..idx].trim_end(),
        None => trimmed,
    };
    let end = head.len();
    let mut start = end;
    for (idx, c) in head.char_indices().rev() {
        if c.is_ascii_alphanumeric() || c == '_' {
            start = idx;
        } else {
            break;
        }
    }
    if start == end {
        return None;
    }
    let name = &head[start..end];
    if name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(name.to_string())
}

fn addr_of_matches(body: &[char], ident: &str) -> Vec<(usize, usize)> {
    let pat = re(&format!(r"(?&)\s*\b{ident}\b"));
    pat.find_all(body).into_iter().map(|hit| span(&hit, 0)).collect()
}

fn word_count(body: &[char], ident: &str) -> usize {
    re(&format!(r"\b{ident}\b")).find_all(body).len()
}

fn home_alias_edits(body: &[char], body_base: usize, last_fixed: &str) -> Option<Vec<Edit>> {
    // Match `    <type> *home;\n` and `    home = &last_fixed;\n` where every other use of
    // `home` in the body is `*home`.
    let assign_pat = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*(?&)[ \t]*{last_fixed}[ \t]*;[ \t]*\r?\n?"
    ));
    let hits = assign_pat.find_all(body);
    if hits.len() != 1 {
        return None;
    }
    let hit = &hits[0];
    let home: String = group(body, hit, 1).iter().collect();
    if home == last_fixed {
        return None;
    }
    let (assign0, assign1) = span(hit, 0);

    let decl_pat = re_m(&format!(
        r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+\*[ \t]*{home}[ \t]*;[ \t]*\r?\n?"
    ));
    let decl_hits = decl_pat.find_all(body);
    if decl_hits.len() != 1 {
        return None;
    }
    let (decl0, decl1) = span(&decl_hits[0], 0);

    let deref_pat = re(&format!(r"\*\s*\b{home}\b"));
    let deref_hits: Vec<(usize, usize)> = deref_pat
        .find_all(body)
        .into_iter()
        .map(|h| span(&h, 0))
        .filter(|&(d0, _)| {
            // Exclude the pointer declaration `*home` itself.
            !(d0 >= decl0 && d0 < decl1)
        })
        .collect();
    // `*home++` and `home[1]` move on from the home slot, which the parameter's name can't say
    let moves = |&(_, d1): &(usize, usize)| {
        let next: String = body[d1..].iter().filter(|c| !c.is_whitespace()).take(2).collect();
        next == "++" || next == "--" || next.starts_with('[')
    };
    if deref_hits.is_empty() || deref_hits.iter().any(moves) {
        return None;
    }

    // Total word occurrences of `home` in body must be: 1 decl + 1 assign + deref_hits.len().
    if word_count(body, &home) != 2 + deref_hits.len() {
        return None;
    }

    let mut edits: Vec<Edit> = Vec::new();
    edits.push((body_base + decl0, body_base + decl1, vec![]));
    edits.push((body_base + assign0, body_base + assign1, vec![]));
    for (d0, d1) in deref_hits {
        edits.push((body_base + d0, body_base + d1, cs(last_fixed)));
    }
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some((lparen, rparen)) = find_param_parens(clean, part.opening) else {
        return vec![];
    };
    let param_slice = &clean[lparen + 1..rparen];
    let param_str: String = param_slice.iter().collect();
    if param_str.contains("...") {
        return vec![];
    }
    let params = split_top_level_commas(param_slice);
    if params.len() < 2 {
        return vec![];
    }
    let mut names = Vec::with_capacity(params.len());
    for p in &params {
        let Some(n) = param_name(p) else {
            return vec![];
        };
        names.push(n);
    }

    let body_base = part.opening + 1;
    let body_end = part.end.saturating_sub(1);
    if body_base >= body_end || body_end > clean.len() {
        return vec![];
    }
    let body = &clean[body_base..body_end];

    let mut split_at: Option<(usize, Vec<(usize, usize)>)> = None;
    for k in 1..names.len() {
        let addrs = addr_of_matches(body, &names[k]);
        if addrs.is_empty() {
            continue;
        }
        // `names[k]` may only appear as `&names[k]`, and all later params must be unused.
        if word_count(body, &names[k]) != addrs.len() {
            continue;
        }
        if (k + 1..names.len()).any(|j| word_count(body, &names[j]) != 0) {
            continue;
        }
        // `(&last + 1)` is the next word only past a parameter a word wide
        let word = re(r"^\s*(?:const\s+)?(?:(?:s32|u32|int|long|unsigned|signed|unsigned\s+int|M2C_UNK|M2C_UNK32)\s+[A-Za-z_]\w*|[\w\s]*\*[\s*]*[A-Za-z_]\w*)\s*$");
        if word.search(&cs(&params[k - 1]), 0).is_none() {
            continue;
        }
        split_at = Some((k, addrs));
        break;
    }

    let Some((k, addrs)) = split_at else {
        return vec![];
    };
    let last_fixed = &names[k - 1];
    let new_params = format!("{}, ...", params[..k].join(", "));
    let addr_repl = cs(&format!("(&{last_fixed} + 1)"));

    let mut base_edits: Vec<Edit> = Vec::new();
    base_edits.push((lparen + 1, rparen, cs(&new_params)));
    for (a0, a1) in addrs {
        base_edits.push((body_base + a0, body_base + a1, addr_repl.clone()));
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    out.push((cs(FAMILY), edit(source, &base_edits)));

    // the taken parameter stays named and only the unread ones after it become `...`: under IDO `&arg1` of a variadic
    // function keeps `arg1` in its home without spilling `$a0`, in the eight bytes more that a variadic frame has
    if k + 1 < names.len() {
        let kept = cs(&format!("{}, ...", params[..=k].join(", ")));
        out.push((cs(FAMILY), edit(source, &[(lparen + 1, rparen, kept)])));
    }

    if let Some(extra) = home_alias_edits(body, body_base, last_fixed) {
        let mut combined = base_edits.clone();
        combined.extend(extra);
        out.push((cs(FAMILY), edit(source, &combined)));
    }

    // GCC's own `va_start`: it takes no address, so the last named parameter gets no home store of its own (KMC and SN
    // 2.7.2 already spill from that register on). IDO has no such builtin and refuses the child.
    let builtin = cs(&format!("__builtin_next_arg({last_fixed})"));
    let with_builtin: Vec<Edit> = base_edits.iter().map(|(a, b, t)| (*a, *b, if *t == addr_repl { builtin.clone() } else { t.clone() })).collect();
    out.push((cs(FAMILY), edit(source, &with_builtin)));

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "variadic_prototype.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string(slice: &[char]) -> String {
        slice.iter().collect()
    }

    #[test]
    fn rewrites_four_arg_varargs_and_home_alias() {
        let src = cs(
            "void func_80231D58(s32 arg0, s32 arg1, s32 arg2, s32 arg3) {\n\
             \x20   u8 *ap;\n\
             \x20   s32 key;\n\
             \x20   s32 *home;\n\
             \n\
             \x20   home = &arg0;\n\
             \x20   key = *home;\n\
             \x20   ap = (u8 *)&arg1;\n\
             \x20   while (key != 0) {\n\
             \x20       key = *(s32 *)ap;\n\
             \x20       ap += 4;\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("func_80231D58"));
        assert_eq!(res.len(), 4);
        assert!(to_string(&res[3].1).contains("__builtin_next_arg(arg0)"));
        assert_eq!(to_string(&res[0].0), FAMILY);
        let v1 = to_string(&res[0].1);
        assert!(v1.contains("void func_80231D58(s32 arg0, ...)"));
        assert!(v1.contains("ap = (u8 *)(&arg0 + 1);"));
        assert!(v1.contains("home = &arg0;"));

        assert!(to_string(&res[1].1).contains("(s32 arg0, s32 arg1, ...)") && to_string(&res[1].1).contains("ap = (u8 *)&arg1;"));
        let v2 = to_string(&res[2].1);
        assert!(v2.contains("void func_80231D58(s32 arg0, ...)"));
        assert!(v2.contains("ap = (u8 *)(&arg0 + 1);"));
        assert!(!v2.contains("s32 *home;"));
        assert!(!v2.contains("home = &arg0;"));
        assert!(v2.contains("key = arg0;"));
    }

    #[test]
    fn rewrites_two_fixed_params_before_ellipsis() {
        let src = cs(
            "void log_fmt(void *ctx, char *fmt, s32 arg2, s32 arg3) {\n\
             \x20   u8 *ap;\n\
             \x20   ap = (u8 *)&arg2;\n\
             \x20   emit(ctx, fmt, ap);\n\
             }\n",
        );
        let res = variants(&src, &cs("log_fmt"));
        assert_eq!(res.len(), 3);
        let v1 = to_string(&res[0].1);
        assert!(v1.contains("void log_fmt(void *ctx, char *fmt, ...)"));
        assert!(v1.contains("ap = (u8 *)(&fmt + 1);"));
    }

    #[test]
    fn skips_when_later_param_is_used() {
        let src = cs(
            "s32 f(s32 arg0, s32 arg1, s32 arg2, s32 arg3) {\n\
             \x20   s32 *p = &arg1;\n\
             \x20   return *p + arg2;\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }

    #[test]
    fn skips_already_variadic_function() {
        let src = cs(
            "void f(s32 arg0, ...) {\n\
             \x20   u8 *ap = (u8 *)(&arg0 + 1);\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}

#[cfg(test)]
mod dec30_tests {
    use super::*;

    #[test]
    fn a_narrow_last_parameter_has_no_next_word() {
        let made = |last: &str| variants(&cs(&format!("void f({last} a, s32 b) {{\n    g(&b);\n}}\n")), &cs("f")).len();
        assert!(made("s32") > 0);
        assert!(made("char *") > 0);
        assert_eq!(made("u8"), 0);
        assert_eq!(made("f32"), 0);
    }
}
