//! m2c_exit_join_store: an m2c loop whose exits each recompute a value (`var_v0_1 = var_s0 * 4;`) and each store the
//! same field from it, one arm's store in a `do { } while (0);`, with the key's second byte read through an invariant sum
//! (`M2C_FIELD((arg1 + 8), u8 *, 1)`) and a flag zeroed just before the loop's call.
//!
//! Three rewrites that only pay off together (a 64-instruction KMC GCC 2.7.2 record lookup: 540 -> 410, where each one
//! alone gave 573, 742 or 230, and the 230 state is a dead end for every library family):
//! - the invariant sum as a pointer local set after the counter's initialisation, `key = (u8 *) arg1 + 8;`, read
//!   `key[1]`: loop.c then keeps it in a saved register as the target does (`addiu $s3, $s2, 8` in the prologue);
//! - `v = 0;` moved after the call that follows it, so the flag does not live across the call (a saved register);
//! - the per-exit copies and stores merged into one store after the `if`/`else`, the address computed in a
//!   `do { p = ...; } while (0);` and the constant of the next field store held in a local (`one = 1;`): reorg fills
//!   each exit's delay slot from the join itself (the target's `sll` in every slot), and the fence keeps the address
//!   chain ahead of the call's argument moves.
//!
//! The combined child comes first; each part alone follows, for chains. From the combined child the library's
//! `default_into_then`, `fence_edge_in` and `fence_sum_offset_barrier` reach the match (410 -> 210 -> 120 -> 0).

use super::integer_repair_support::view;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_exit_join_store",
    families: &["m2c_exit_join_store"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_exit_join_store";

fn word_at(text: &str, at: usize, len: usize) -> bool {
    let before = text[..at].chars().last();
    let after = text[at + len..].chars().next();
    let w = |c: Option<char>| matches!(c, Some(ch) if ch == '_' || ch.is_ascii_alphanumeric());
    !w(before) && !w(after)
}

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| word_at(text, at, word.len()))
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch == '_' || ch.is_ascii_alphabetic()) && c.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn fresh(text: &str, base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while has_word(text, &name) {
        name = format!("{base}{n}");
        n += 1;
    }
    name
}

/// `M2C_FIELD((P + K), T *, off)` inside the loop: a `T *` local set to `(T *) P + K` after the first `x = 0;` before
/// the first loop label, read `local[off]`.
fn invariant_base(func: &str) -> Option<String> {
    let start = func.find("M2C_FIELD((")?;
    let rest = &func[start + "M2C_FIELD((".len()..];
    let close = rest.find(')')?;
    let inner = &rest[..close];
    let (p, k) = inner.split_once('+')?;
    let (p, k) = (p.trim(), k.trim());
    if !is_ident(p) || !k.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') {
        return None;
    }
    let after = rest[close + 1..].trim_start().strip_prefix(',')?;
    let end = after.find(')')?;
    let parts: Vec<&str> = after[..end].split(',').map(|s| s.trim()).collect();
    if parts.len() != 2 || !parts[0].ends_with('*') {
        return None;
    }
    let ty = parts[0].trim_end_matches('*').trim();
    let off = parts[1];
    // `p + k` counts bytes only where `p` points at bytes (or nothing) or is an integer: anything wider scales `k`
    let bytes = ["void *", "u8 *", "s8 *", "s32 ", "u32 "];
    let declared = |kind: &str| func.match_indices(&format!("{kind}{p}")).any(|(at, m)| word_at(func, at, m.len()));
    if !bytes.iter().any(|kind| declared(kind)) {
        return None;
    }
    let narrow = matches!(ty, "u8" | "s8");
    let mut depth = 0i32;
    let mut stop = None;
    for (i, ch) in func[start..].char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                stop = Some(start + i + 1);
                break;
            }
        }
    }
    let call = &func[start..stop?];
    let key = fresh(func, "key");
    let lines: Vec<&str> = func.lines().collect();
    let label = lines.iter().position(|l| {
        let t = l.trim();
        t.ends_with(':') && is_ident(&t[..t.len() - 1]) && t != "default:"
    })?;
    let init = (0..label).rev().find(|&i| {
        let t = lines[i].trim();
        t.ends_with("= 0;") && t.split('=').next().map_or(false, |v| is_ident(v.trim()))
    })?;
    let first_blank = lines.iter().position(|l| l.trim().is_empty())?;
    if first_blank >= init {
        return None;
    }
    let ind = indent_of(lines[init]).to_string();
    let mut out: Vec<String> = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i == first_blank {
            out.push(format!("{ind}{} *{key};", if narrow { ty } else { "u8" }));
        }
        let read = if narrow { format!("{key}[{off}]") } else { format!("(*({ty} *)({key} + {off}))") };
        out.push(l.replace(call, &read));
        if i == init {
            out.push(format!("{ind}{key} = ({} *){p} + {k};", if narrow { ty } else { "u8" }));
        }
    }
    Some(out.join("\n") + if func.ends_with('\n') { "\n" } else { "" })
}

/// `v = 0;` directly before `x = f(...);` that does not name `v`: swapped.
fn zero_after_call(func: &str) -> Option<String> {
    let mut lines: Vec<String> = func.lines().map(String::from).collect();
    for i in 0..lines.len().saturating_sub(1) {
        let t = lines[i].trim();
        let Some(v) = t.strip_suffix("= 0;").map(|v| v.trim()) else { continue };
        if !is_ident(v) {
            continue;
        }
        let next = lines[i + 1].trim();
        if next.contains('(') && next.ends_with(");") && next.contains('=') && !next.starts_with("if") && !has_word(next, v) {
            let ind = indent_of(&lines[i + 1]).to_string();
            let a = format!("{ind}{}", lines[i].trim());
            lines[i] = lines[i + 1].clone();
            lines[i + 1] = a;
            return Some(lines.join("\n") + if func.ends_with('\n') { "\n" } else { "" });
        }
    }
    None
}

/// A local assigned only `v = R;` (two or more times, one `R`) and read only in stores to one field: the stores merged
/// into one after the block that holds the last of them, the address fenced and the next field's constant in a local.
fn exit_join(func: &str) -> Option<String> {
    let lines: Vec<&str> = func.lines().collect();
    for (di, decl) in lines.iter().enumerate() {
        let t = decl.trim();
        let Some(v) = t.strip_prefix("s32 ").and_then(|r| r.strip_suffix(';')).map(str::trim) else { continue };
        if !is_ident(v) {
            continue;
        }
        let mut assigns = vec![];
        let mut stores = vec![];
        let mut rhs: Option<String> = None;
        let mut ok = true;
        for (i, l) in lines.iter().enumerate() {
            if i == di || !has_word(l, v) {
                continue;
            }
            let lt = l.trim();
            if let Some(r) = lt.strip_prefix(&format!("{v} = ")).and_then(|r| r.strip_suffix(';')) {
                if has_word(r, v) || rhs.as_deref().map_or(false, |x| x != r) {
                    ok = false;
                    break;
                }
                rhs = Some(r.to_string());
                assigns.push(i);
            } else if lt.contains("= (") && lt.ends_with(';') && !lt.starts_with("if") {
                stores.push(i);
            } else {
                ok = false;
                break;
            }
        }
        let Some(r) = rhs else { continue };
        if !ok || assigns.len() < 2 || stores.len() < 2 {
            continue;
        }
        let lhs_of = |i: usize| -> Option<String> {
            let lt = lines[i].trim().trim_start_matches("do {").trim();
            Some(lt.split(" = ").next()?.trim().to_string())
        };
        let lhs = lhs_of(stores[0])?;
        if stores.iter().any(|&i| lhs_of(i).as_deref() != Some(&lhs)) {
            continue;
        }
        let last = *stores.last().unwrap();
        let body = lines[last].trim().trim_start_matches("do {").trim();
        let value = body.split_once(" = ")?.1;
        let value = value.trim_end_matches("} while (0);").trim().trim_end_matches(';').trim();
        let value = value.replace(&format!("({v} + "), &format!("({r} + "));
        if has_word(&value, v) {
            continue;
        }
        let cast = value.strip_prefix('(').and_then(|x| x.split_once(')')).map(|(c, _)| c.trim().to_string());
        let ty = match cast {
            Some(c) if c.ends_with('*') && c.chars().all(|ch| ch == '_' || ch == '*' || ch == ' ' || ch.is_ascii_alphanumeric()) => c,
            _ => "s32".to_string(),
        };
        let ind_last = indent_of(lines[last]).len();
        let close = (last + 1..lines.len()).find(|&i| lines[i].trim() == "}" && indent_of(lines[i]).len() < ind_last)?;
        let outer = indent_of(lines[close]).to_string();
        let p = fresh(func, "p");
        let one = fresh(func, "one");
        // the next field store of a literal after the block
        let next = (close + 1..lines.len()).find(|&i| !lines[i].trim().is_empty())?;
        let nt = lines[next].trim();
        let lit = nt.strip_suffix(';').and_then(|x| x.rsplit_once(" = ")).filter(|(_, l)| l.trim().chars().all(|c| c.is_ascii_digit()));
        let mut block = vec![format!("{outer}{{ {ty} {p}; s32 {one}; do {{ {p} = {value}; }} while (0);")];
        let mut skip_next = false;
        if let Some((l2, litv)) = lit {
            block.push(format!("{outer}{one} = {};", litv.trim()));
            block.push(format!("{outer}{lhs} = {p};"));
            block.push(format!("{outer}{} = {one}; }}", l2.trim()));
            skip_next = true;
        } else {
            block[0] = format!("{outer}{{ {ty} {p}; do {{ {p} = {value}; }} while (0);");
            block.push(format!("{outer}{lhs} = {p}; }}"));
        }
        let mut out: Vec<String> = vec![];
        for (i, l) in lines.iter().enumerate() {
            if i == di || assigns.contains(&i) || stores.contains(&i) || (skip_next && i == next) {
                continue;
            }
            out.push(l.to_string());
            if i == close {
                out.extend(block.iter().cloned());
            }
        }
        // an `else` left with only blank lines is dropped
        let mut text = out.join("\n");
        let mut from = 0;
        while let Some(rel) = text[from..].find("} else {") {
            let at = from + rel;
            let tail = &text[at + "} else {".len()..];
            match tail.find('}') {
                Some(end) if tail[..end].trim().is_empty() => {
                    text = format!("{}}}{}", &text[..at], &tail[end + 1..]);
                }
                _ => from = at + 1,
            }
        }
        if func.ends_with('\n') {
            text.push('\n');
        }
        return Some(text);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let start = source[..part.opening].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let func: String = source[start..part.end].iter().collect();
    if func.contains("/*") || func.contains("//") {
        return vec![];
    }
    let steps: [fn(&str) -> Option<String>; 3] = [invariant_base, zero_after_call, exit_join];
    let mut children: Vec<String> = vec![];
    let mut all = func.clone();
    let mut applied = 0;
    for step in steps {
        if let Some(next) = step(&all) {
            all = next;
            applied += 1;
        }
    }
    if applied >= 2 {
        children.push(all);
    }
    for step in steps {
        if let Some(one) = step(&func) {
            if !children.contains(&one) {
                children.push(one);
            }
        }
    }
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[part.end..].iter().collect();
    children
        .into_iter()
        .filter(|c| *c != func)
        .map(|c| (FAMILY.chars().collect(), format!("{prefix}{c}{suffix}").chars().collect()))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_exit_join_store.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::variants;

    const SOURCE: &str = "void f(void *arg0, void *arg1, s32 arg2) {
    s32 var_v0_1;
    s32 var_s0;
    s32 var_v0_2;
    s32 var_v1;
    u8 temp_a1;
    void *temp_v0;

    var_s0 = 0;
loop_1:
    if (var_s0 < 0xF) {
        var_v1 = 0;
        temp_v0 = g(arg0, var_s0);
        temp_a1 = M2C_FIELD(temp_v0, u8 *, 0);
        if (temp_a1 == M2C_FIELD(arg1, u8 *, 8)) {
            var_v1 = M2C_FIELD(temp_v0, u8 *, 1) == M2C_FIELD((arg1 + 8), u8 *, 1);
        }
        var_v0_1 = var_s0 * 4;
        if (var_v1 == 0) {
            var_v0_2 = 0;
            var_v0_1 = var_s0 * 4;
            if (var_v0_2 == 0) {
                var_s0 += 1;
                goto loop_1;
            }
        }
      M2C_FIELD(arg0, void **, 0) = (void *) (((var_v0_1 + var_s0) * 0x10) + arg0 + 0x168A);
    } else {
        var_v0_1 = var_s0 * 4;
      do { M2C_FIELD(arg0, void **, 0) = (void *) (((var_v0_1 + var_s0) * 0x10) + (s32)arg0 + 0x168A); } while (0);
    }

    M2C_FIELD(arg0, s32 *, 8) = 1;
    M2C_FIELD(arg0, s32 *, 4) = 8;
    h(arg1, arg2, 2);
}
";

    fn run(source: &str) -> Vec<String> {
        let s: Vec<char> = source.chars().collect();
        variants(&s, &"f".chars().collect::<Vec<_>>()).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn combined_child_has_all_three_rewrites() {
        let children = run(SOURCE);
        let c = &children[0];
        assert!(c.contains("    u8 *key;\n"), "{c}");
        assert!(c.contains("    var_s0 = 0;\n    key = (u8 *)arg1 + 8;\nloop_1:"), "{c}");
        assert!(c.contains("== key[1];"), "{c}");
        assert!(c.contains("temp_v0 = g(arg0, var_s0);\n        var_v1 = 0;"), "{c}");
        assert!(!c.contains("var_v0_1"), "{c}");
        assert!(!c.contains("else"), "{c}");
        assert!(c.contains(
            "    }\n    { void * p; s32 one; do { p = (void *) (((var_s0 * 4 + var_s0) * 0x10) + (s32)arg0 + 0x168A); } while (0);\n    one = 1;\n    M2C_FIELD(arg0, void **, 0) = p;\n    M2C_FIELD(arg0, s32 *, 8) = one; }\n\n    M2C_FIELD(arg0, s32 *, 4) = 8;"
        ), "{c}");
        assert_eq!(children.len(), 4);
    }

    #[test]
    fn plain_function_has_no_child() {
        assert!(run("s32 f(s32 a) {\n    return a + 1;\n}\n").is_empty());
    }

    #[test]
    fn registry_runs_it() {
        use crate::registry::{self, Context};
        assert!(!registry::run("m2c_exit_join_store", &Context::new(SOURCE, "f")).unwrap().is_empty());
    }
    #[test]
    fn a_wider_read_through_the_sum_keeps_its_byte_offset() {
        let wide = SOURCE.replace("M2C_FIELD((arg1 + 8), u8 *, 1)", "M2C_FIELD((arg1 + 8), s32 *, 4)");
        assert!(run(&wide)[0].contains("== (*(s32 *)(key + 4));"));
        let typed = SOURCE.replace("void *arg1", "s32 *arg1");
        assert!(run(&typed).iter().all(|c| !c.contains("key")));
    }

}
