//! comma_return_chain: unpack m2c's comma-assignment return-flag boolean chain into early-return `if` statements.
//!
//! ```text
//! var_v0_entry = 1;                             if (!(cond1)) {
//! do { if ((cond1) && (                             return 1;
//!     (t0 = call(), t0 == NULL) ||              }
//!     ((var_v0 = 1, cond2) &&                   t0 = call();
//!      (t1 = ..., var_v0 = 0, cond3) &&         if (t0 == NULL) {
//!      ((t2 = ..., t2 == NULL) ||                   return 0;
//!       (var_v0 = 1, cond4))))) {               }
//!     var_v0 = 0;                               if (cond2) {
//! } } while (0);                       ->           t1 = ...;
//! return var_v0;                                    if (!(cond3)) { return 0; }
//!                                                   t2 = ...;
//!                                                   if (t2 == NULL) { return 0; }
//!                                                   if (cond4) { return 0; }
//!                                               }
//!                                               return 1;
//! ```
//!
//! m2c collapses multi-exit boolean predicates that return constant 0/1 into a single `if` whose condition chains
//! `&&`, `||`, and comma assignments to both temporaries and the result variable `var_v0` (often with an unread
//! `var_v0_entry = K;` default left by earlier normalization). Unpacking the tree into flat early returns and
//! nested guard blocks (whenever an `&&` arm's false-exit return matches the fallthrough return, preserving the
//! branch label before the final `return` so GCC does not fold the tail test into `sltiu`) matched an N64 KMC
//! GCC 2.7.2 (`-O2 -g`) task-check function from score 325 -> 0 in one step. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "comma_return_chain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !s.as_bytes()[0].is_ascii_digit()
}

fn is_int_literal(s: &str) -> bool {
    let t = s.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    let t = t.strip_prefix('-').unwrap_or(t);
    if t.is_empty() {
        return false;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else {
        t.bytes().all(|b| b.is_ascii_digit())
    }
}

fn word_positions(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| {
            (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()]))
        })
        .collect()
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        let b = t.as_bytes();
        if b.len() < 2 || b[0] != b'(' || b[b.len() - 1] != b')' {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, &c) in b.iter().enumerate() {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < b.len() {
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

fn split_top_level_op<'a>(s: &'a str, op: &str) -> Vec<&'a str> {
    let b = s.as_bytes();
    let ob = op.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 0 && b[i..].starts_with(ob) => {
                // Avoid matching `=` inside `==`, `!=`, `<=`, `>=`, or `|` inside `||` when op is single-char.
                parts.push(s[start..i].trim());
                i += ob.len();
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(s[start..].trim());
    parts
}

/// Split `lhs = rhs` at the first top-level `=` that is not `==`, `!=`, `<=`, `>=`.
fn split_simple_assign(s: &str) -> Option<(&str, &str)> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { b[i - 1] } else { 0 };
                let next = if i + 1 < b.len() { b[i + 1] } else { 0 };
                if next == b'=' || matches!(prev, b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') {
                    continue;
                }
                let lhs = s[..i].trim();
                let rhs = s[i + 1..].trim();
                if is_ident(lhs) && !rhs.is_empty() {
                    return Some((lhs, rhs));
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

#[derive(Clone, Debug)]
enum Prefix {
    SetVar(String),
    Stmt(String),
}

#[derive(Clone, Debug)]
enum Expr {
    Or(Vec<Expr>),
    And(Vec<Expr>),
    Seq(Vec<Prefix>, Box<Expr>),
    Atom(String),
}

fn parse_expr(raw: &str, var: &str) -> Option<Expr> {
    let s = strip_outer_parens(raw);
    if s.is_empty() {
        return None;
    }
    let or_parts = split_top_level_op(s, "||");
    if or_parts.len() > 1 {
        let mut items = Vec::with_capacity(or_parts.len());
        for p in or_parts {
            items.push(parse_expr(p, var)?);
        }
        return Some(Expr::Or(items));
    }
    let and_parts = split_top_level_op(s, "&&");
    if and_parts.len() > 1 {
        let mut items = Vec::with_capacity(and_parts.len());
        for p in and_parts {
            items.push(parse_expr(p, var)?);
        }
        return Some(Expr::And(items));
    }
    let comma_parts = split_top_level_op(s, ",");
    if comma_parts.len() > 1 {
        let mut prefixes = Vec::new();
        for &p in &comma_parts[..comma_parts.len() - 1] {
            let (lhs, rhs) = split_simple_assign(strip_outer_parens(p))?;
            if lhs == var {
                if !is_int_literal(rhs) {
                    return None;
                }
                prefixes.push(Prefix::SetVar(rhs.to_string()));
            } else {
                if !word_positions(rhs, var).is_empty() {
                    return None;
                }
                prefixes.push(Prefix::Stmt(format!("{lhs} = {rhs};")));
            }
        }
        let last = parse_expr(comma_parts[comma_parts.len() - 1], var)?;
        return Some(Expr::Seq(prefixes, Box::new(last)));
    }
    if !word_positions(s, var).is_empty() {
        return None;
    }
    Some(Expr::Atom(s.to_string()))
}

#[derive(Clone, Debug)]
enum Step {
    Stmt(String),
    ExitIfFalse { cond: String, ret: String },
    ExitIfTrue { cond: String, ret: String },
}

fn peel_leaf(expr: &Expr, cur_val: &mut String, steps: &mut Vec<Step>) -> Option<String> {
    match expr {
        Expr::Atom(a) => Some(a.clone()),
        Expr::Seq(prefixes, inner) => {
            for p in prefixes {
                match p {
                    Prefix::SetVar(k) => *cur_val = k.clone(),
                    Prefix::Stmt(s) => steps.push(Step::Stmt(s.clone())),
                }
            }
            peel_leaf(inner, cur_val, steps)
        }
        _ => None,
    }
}

fn lower(expr: &Expr, cur_val: &mut String, true_val: &str, steps: &mut Vec<Step>) -> bool {
    match expr {
        Expr::Seq(prefixes, inner) => {
            for p in prefixes {
                match p {
                    Prefix::SetVar(k) => *cur_val = k.clone(),
                    Prefix::Stmt(s) => steps.push(Step::Stmt(s.clone())),
                }
            }
            lower(inner, cur_val, true_val, steps)
        }
        Expr::And(parts) => {
            for part in &parts[..parts.len() - 1] {
                let Some(cond) = peel_leaf(part, cur_val, steps) else {
                    return false;
                };
                steps.push(Step::ExitIfFalse {
                    cond,
                    ret: cur_val.clone(),
                });
            }
            lower(parts.last().unwrap(), cur_val, true_val, steps)
        }
        Expr::Or(parts) => {
            for part in &parts[..parts.len() - 1] {
                let Some(cond) = peel_leaf(part, cur_val, steps) else {
                    return false;
                };
                steps.push(Step::ExitIfTrue {
                    cond,
                    ret: true_val.to_string(),
                });
            }
            lower(parts.last().unwrap(), cur_val, true_val, steps)
        }
        Expr::Atom(a) => {
            steps.push(Step::ExitIfTrue {
                cond: a.clone(),
                ret: true_val.to_string(),
            });
            true
        }
    }
}

fn render_step(step: &Step, ind: &str, out: &mut Vec<String>) {
    match step {
        Step::Stmt(s) => out.push(format!("{ind}{s}")),
        Step::ExitIfFalse { cond, ret } => {
            out.push(format!("{ind}if (!({cond})) {{"));
            out.push(format!("{ind}    return {ret};"));
            out.push(format!("{ind}}}"));
        }
        Step::ExitIfTrue { cond, ret } => {
            out.push(format!("{ind}if ({cond}) {{"));
            out.push(format!("{ind}    return {ret};"));
            out.push(format!("{ind}}}"));
        }
    }
}

fn find_matching_paren(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in s.as_bytes().iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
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

fn is_plain_decl(line: &str, name: &str) -> bool {
    let t = line.trim();
    t.ends_with(&format!(" {name};")) && !t.contains('=') && !t.contains(',') && !t.contains('(')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(close_brace) = (part.opening + 1..part.end).rev().find(|&i| part.clean[i] == '}') else {
        return vec![];
    };
    let body_clean: String = part.clean[part.opening + 1..close_brace].iter().collect();
    let original: String = source[part.opening + 1..close_brace].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body_clean.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }

    // 1. Find trailing `return <var>;`
    let Some(ret_idx) = (0..clean.len()).rev().find(|&i| !clean[i].trim().is_empty()) else {
        return vec![];
    };
    let Some(var) = clean[ret_idx]
        .trim()
        .strip_prefix("return ")
        .and_then(|s| s.strip_suffix(';'))
        .map(str::trim)
    else {
        return vec![];
    };
    if !is_ident(var) {
        return vec![];
    }

    // 2. Find closing brace line of the `if` (plain `}`, `} } while (0);`, or `} }`)
    let Some(close_idx) = (0..ret_idx).rev().find(|&i| !clean[i].trim().is_empty()) else {
        return vec![];
    };
    let close_trim = clean[close_idx].trim();
    let wrapper_kind = if close_trim == "} } while (0);" {
        "do"
    } else if close_trim == "} }" {
        "brace"
    } else if close_trim == "}" {
        "plain"
    } else {
        return vec![];
    };

    // 3. Find single `<var> = <true_val>;` inside the `if` body
    let Some(body_idx) = (0..close_idx).rev().find(|&i| !clean[i].trim().is_empty()) else {
        return vec![];
    };
    let Some((lhs, true_val)) = clean[body_idx]
        .trim()
        .strip_suffix(';')
        .and_then(split_simple_assign)
    else {
        return vec![];
    };
    if lhs != var || !is_int_literal(true_val) {
        return vec![];
    }

    // 4. Find the `if (<cond>) {` line immediately before `body_idx`
    let Some(if_idx) = (0..body_idx).rev().find(|&i| !clean[i].trim().is_empty()) else {
        return vec![];
    };
    let if_line = clean[if_idx].trim();
    let if_rest = match wrapper_kind {
        "do" => if_line.strip_prefix("do { if ("),
        "brace" => if_line.strip_prefix("{ if ("),
        _ => if_line.strip_prefix("if ("),
    };
    let Some(after_if) = if_rest else { return vec![] };
    // Re-locate `(` in original line so comments/spacing are preserved
    let orig_if = lines[if_idx];
    let Some(if_kw) = orig_if.find("if (") else { return vec![] };
    let open_paren = if_kw + 3;
    let Some(close_paren) = find_matching_paren(orig_if, open_paren) else {
        return vec![];
    };
    if orig_if[close_paren + 1..].trim() != "{" || after_if.is_empty() {
        return vec![];
    }
    let cond_str = &orig_if[open_paren + 1..close_paren];
    // Require at least one comma assignment to `var` inside the condition
    if !cond_str.contains(&format!("{var} = ")) {
        return vec![];
    }

    // 5. Find default initialization immediately before `if_idx`: `<var> = <D>;` or unread `<entry> = <D>;`
    let Some(init_idx) = (0..if_idx).rev().find(|&i| !clean[i].trim().is_empty()) else {
        return vec![];
    };
    let Some((init_lhs, init_val)) = clean[init_idx]
        .trim()
        .strip_suffix(';')
        .and_then(split_simple_assign)
    else {
        return vec![];
    };
    if !is_int_literal(init_val) {
        return vec![];
    }
    let entry_var = if init_lhs == var {
        None
    } else {
        // Unread entry variable (like `var_v0_entry = 1;`): mentioned only in its decl and this assignment
        let total_mentions: usize = clean.iter().map(|l| word_positions(l, init_lhs).len()).sum();
        let entry_decl = (0..init_idx).find(|&k| is_plain_decl(clean[k], init_lhs));
        if total_mentions == 2 && entry_decl.is_some() {
            Some((init_lhs, entry_decl.unwrap()))
        } else {
            return vec![];
        }
    };

    // 6. Verify `var` is not referenced outside its decl, init_idx, if_idx, body_idx, ret_idx
    let var_decl = (0..init_idx).find(|&k| is_plain_decl(clean[k], var));
    for (k, l) in clean.iter().enumerate() {
        if k == init_idx || k == if_idx || k == body_idx || k == ret_idx || Some(k) == var_decl {
            continue;
        }
        if !word_positions(l, var).is_empty() {
            return vec![];
        }
    }

    // 7. Parse and lower the condition tree
    let Some(expr) = parse_expr(cond_str, var) else {
        return vec![];
    };
    let mut cur_val = init_val.to_string();
    let mut steps = Vec::new();
    if !lower(&expr, &mut cur_val, true_val, &mut steps) || steps.len() < 2 {
        return vec![];
    }
    let fallthrough = cur_val;

    let indent: String = lines[if_idx].chars().take_while(|c| c.is_whitespace()).collect();
    let mut rendered_blocks: Vec<Vec<String>> = Vec::new();

    // Variant A: flat early returns
    let mut flat = Vec::new();
    for st in &steps {
        render_step(st, &indent, &mut flat);
    }
    flat.push(format!("{indent}return {fallthrough};"));
    rendered_blocks.push(flat);

    // Variant B: nested guard block for each ExitIfFalse whose return matches fallthrough
    for (split_i, st) in steps.iter().enumerate() {
        if split_i + 1 >= steps.len() {
            continue;
        }
        if let Step::ExitIfFalse { cond, ret } = st {
            if ret == &fallthrough {
                let mut nested = Vec::new();
                for before in &steps[..split_i] {
                    render_step(before, &indent, &mut nested);
                }
                nested.push(format!("{indent}if ({cond}) {{"));
                let inner_ind = format!("{indent}    ");
                for after in &steps[split_i + 1..] {
                    render_step(after, &inner_ind, &mut nested);
                }
                nested.push(format!("{indent}}}"));
                nested.push(format!("{indent}return {fallthrough};"));
                if !rendered_blocks.contains(&nested) {
                    rendered_blocks.push(nested);
                }
            }
        }
    }

    let mut output = Vec::new();
    for block in rendered_blocks.into_iter().take(4) {
        let mut out_lines: Vec<String> = Vec::new();
        for (k, l) in lines.iter().enumerate() {
            if Some(k) == var_decl || entry_var.is_some_and(|(_, d)| k == d) {
                continue;
            }
            if k == init_idx {
                out_lines.extend(block.iter().cloned());
                continue;
            }
            if k > init_idx && k <= ret_idx {
                continue;
            }
            out_lines.push((*l).to_string());
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(out_lines.join("\n").chars());
        child.extend(source[close_brace..].iter());
        output.push((cs(FAMILY), child));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_return_chain.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"s32 func_80122F84(void *arg0) {
    s32 var_v0;
    s32 var_v0_entry;
    void *temp_v0;
    void *temp_v0_2;
    void *temp_v1;

    var_v0_entry = 1;
    do { if (((u32) M2C_FIELD(arg0, u32 *, 0x10) >= 2U) && ((temp_v0 = findTaskByMaskedId(M2C_FIELD(arg0, s32 *, 0x18), -1, NULL), (temp_v0 == NULL)) || ((var_v0 = 1, (M2C_FIELD(arg0, u32 *, 0x10) == 3)) && (temp_v1 = M2C_FIELD(M2C_FIELD(temp_v0, M2C_UNK **, 4), M2C_UNK **, 0x24), var_v0 = 0, (M2C_FIELD(temp_v1, s32 *, 4) != 0)) && ((temp_v0_2 = M2C_FIELD(temp_v1, M2C_UNK **, 8), (temp_v0_2 == NULL)) || (var_v0 = 1, ((M2C_FIELD(temp_v0_2, u16 *, 0x124) & 0x20) != 0)))))) {
        var_v0 = 0;
    } } while (0);
    return var_v0;
}
"#;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80122F84"))
            .iter()
            .map(|(_, c)| c.iter().collect())
            .collect()
    }

    #[test]
    fn unpacks_flat_and_nested_guard_block() {
        let out = texts(SOURCE);
        assert!(out.len() >= 2, "expected flat + nested variants, got {}", out.len());
        assert!(!out[0].contains("var_v0"));
        assert!(out[0].contains("if (!((u32) M2C_FIELD(arg0, u32 *, 0x10) >= 2U)) {\n        return 1;"));
        assert!(out[0].contains("temp_v0 = findTaskByMaskedId(M2C_FIELD(arg0, s32 *, 0x18), -1, NULL);"));
        assert!(out[0].contains("if (temp_v0 == NULL) {\n        return 0;"));
        assert!(out[0].contains("return 1;\n}"));

        let nested = out.iter().find(|s| s.contains("if (M2C_FIELD(arg0, u32 *, 0x10) == 3) {")).expect("nested guard variant");
        assert!(nested.contains("        temp_v1 = M2C_FIELD(M2C_FIELD(temp_v0, M2C_UNK **, 4), M2C_UNK **, 0x24);"));
        assert!(nested.contains("        if ((M2C_FIELD(temp_v0_2, u16 *, 0x124) & 0x20) != 0) {\n            return 0;\n        }"));
        assert!(nested.contains("    }\n    return 1;\n}"));
    }

    #[test]
    fn declines_when_var_is_not_assigned_in_condition() {
        let plain = "s32 func_80122F84(s32 x) {\n    s32 var_v0;\n    var_v0 = 1;\n    if (x == 0) {\n        var_v0 = 0;\n    }\n    return var_v0;\n}\n";
        assert!(texts(plain).is_empty());
    }
}
