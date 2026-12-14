//! Rust-only repair: a call argument read from an uninitialised entry copy, written as the loop counter it stood for.
//!
//! m2c writes a halfword counter passed to a call as a register that holds `counter << 16` (the `sll` sits in the
//! loop's delay slot, the `sra` just before the call): `var_a2 = 0; loop: f(var_a2); ...; var_a2 = var_s0 << 0x10;`.
//! A search's entry-copy rewrite (`__repair_entry_var_a2 = var_a2;` above `var_a2 = 0;`) then left the call reading a
//! local that nothing has set yet, an unfaithful program that no later family repairs, so the search stalled (an
//! N64 game's SN GCC 2.8.1 grid caller: 235 under the right compiler). The faithful program passes the counter
//! itself. This family writes that argument back, drops the dead shift and its locals, drops a parameter that is only
//! copied into a local of the same type (`void *arg0_in` ... `arg0 = arg0_in;`), and then offers the loop shapes
//! the counter's loops came from (`guarded_goto_loop`, then `loop_else_break`) as combined children: each step
//! alone leaves the score where it was or worse (the counter alone 235 -> 568 before the loops are structured), so
//! only the combination reaches the match (235 -> 0).

use super::{cs, guarded_goto_loop, loop_else_break, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "entry_copy_counter_argument",
    families: &["entry_copy_counter_argument"],
    needs: &["source", "name"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "entry_copy_counter_argument";
const PREFIX: &str = "__repair_entry_";
const LIMIT: usize = 10;

type Text = Vec<char>;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(is_ident_char)
}

/// Byte offsets of whole-word occurrences of `word` in `s`.
fn word_hits(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = s[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !is_ident_char(b[at - 1] as char);
        let after = end >= b.len() || !is_ident_char(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = at + word.len().max(1);
    }
    out
}

fn replace_word(s: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut last = 0;
    for at in word_hits(s, word) {
        out.push_str(&s[last..at]);
        out.push_str(with);
        last = at + word.len();
    }
    out.push_str(&s[last..]);
    out
}

/// The function's parameter list span (inside the parentheses) and body span (inside the braces).
fn function_spans(src: &str, name: &str) -> Option<((usize, usize), (usize, usize))> {
    for at in word_hits(src, name) {
        let rest = &src[at + name.len()..];
        let trimmed = rest.trim_start();
        if !trimmed.starts_with('(') {
            continue;
        }
        let open = at + name.len() + (rest.len() - trimmed.len());
        let close = open + src[open..].find(')')?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let brace = close + 1 + (src[close + 1..].len() - after.len());
        let mut depth = 0i32;
        for (i, c) in src[brace..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(((open + 1, close), (brace + 1, brace + i)));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// `TYPE name;` declaration line of `local` in `lines`: the line index and the normalised type.
fn declaration(lines: &[String], local: &str) -> Option<(usize, String)> {
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let Some(head) = t.strip_suffix(';') else { continue };
        let head = head.trim_end();
        if !head.ends_with(local) || head.contains('=') || head.contains('(') {
            continue;
        }
        let ty = head[..head.len() - local.len()].trim_end();
        if ty.is_empty() || ty.ends_with(|c: char| is_ident_char(c)) && !head[..head.len() - local.len()].ends_with(' ') {
            continue;
        }
        if word_hits(head, local).len() != 1 {
            continue;
        }
        return Some((i, ty.replace(' ', "")));
    }
    None
}

/// `lhs = rhs;` split from one statement line.
fn assignment(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let eq = t.find('=')?;
    let (lhs, rhs) = (t[..eq].trim(), t[eq + 1..].trim());
    if rhs.starts_with('=') || t[..eq].ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    Some((lhs, rhs))
}

fn uses(lines: &[String], word: &str) -> Vec<usize> {
    lines.iter().enumerate().filter(|(_, l)| !word_hits(l, word).is_empty()).map(|(i, _)| i).collect()
}

/// The counter edit: the call argument read from an uninitialised `__repair_entry_V` written as the counter `C`
/// whose `C << 0x10` m2c stored in `V`, the dead shift and its locals dropped.
fn counter_argument(src: &str, name: &str) -> Option<String> {
    let (params, body) = function_spans(src, name)?;
    let param_names: Vec<String> = src[params.0..params.1]
        .split(',')
        .filter_map(|p| p.trim().rsplit(|c: char| !is_ident_char(c)).next().map(str::to_string))
        .collect();
    let mut lines: Vec<String> = src[body.0..body.1].split('\n').map(str::to_string).collect();
    for i in 0..lines.len() {
        let Some((lhs, rhs)) = assignment(&lines[i]) else { continue };
        let Some(v) = lhs.strip_prefix(PREFIX) else { continue };
        if v != rhs || !is_ident(v) || param_names.iter().any(|p| p == v) {
            continue;
        }
        let (copy, v) = (lhs.to_string(), v.to_string());
        let (vdecl, _) = declaration(&lines, &v)?;
        // V must be read here before anything assigns it: an uninitialised read.
        let set_before = (0..i).any(|k| k != vdecl && assignment(&lines[k]).is_some_and(|(l, _)| l == v));
        if set_before {
            continue;
        }
        // The shift m2c left: `W = C << 0x10;` with W the copied local or one of its split names.
        let mut shift = None;
        for (k, l) in lines.iter().enumerate().skip(i + 1) {
            let Some((w, r)) = assignment(l) else { continue };
            if w != v && !(w.starts_with(&format!("{v}_")) && is_ident(w)) {
                continue;
            }
            let Some((c, amount)) = r.split_once("<<") else { continue };
            let (c, amount) = (c.trim(), amount.trim());
            if (amount == "0x10" || amount == "16") && is_ident(c) && declaration(&lines, c).is_some() {
                shift = Some((k, w.to_string(), c.to_string()));
                break;
            }
        }
        let (k, w, counter) = shift?;
        // The copy may only be read as a call argument.
        let copy_uses = uses(&lines, &copy);
        let copy_decl = declaration(&lines, &copy).map(|d| d.0);
        let reads: Vec<usize> = copy_uses.iter().copied().filter(|&u| u != i && Some(u) != copy_decl).collect();
        if reads.is_empty() || reads.iter().any(|&u| !lines[u].contains('(')) {
            continue;
        }
        for &u in &reads {
            lines[u] = replace_word(&lines[u], &copy, &counter);
        }
        let mut drop: Vec<usize> = vec![i, k];
        drop.extend(copy_decl);
        if w != v {
            if let Some((wd, _)) = declaration(&lines, &w) {
                if uses(&lines, &w).iter().all(|&u| u == wd || u == k) {
                    drop.push(wd);
                }
            }
        }
        // V itself, when all that is left of it is its declaration and constant stores.
        let rest: Vec<usize> = uses(&lines, &v).into_iter().filter(|u| !drop.contains(u)).collect();
        if rest.iter().all(|&u| {
            u == vdecl || assignment(&lines[u]).is_some_and(|(l, r)| l == v && r.parse::<i64>().is_ok() || l == v && r.starts_with("0x"))
        }) {
            drop.extend(rest);
        }
        let kept: Vec<String> = lines.iter().enumerate().filter(|(n, _)| !drop.contains(n)).map(|(_, l)| l.clone()).collect();
        return Some(format!("{}{}{}", &src[..body.0], kept.join("\n"), &src[body.1..]));
    }
    None
}

/// A parameter only copied into a local of the same type (`void *arg0_in` ... `void * arg0; arg0 = arg0_in;`),
/// written as the parameter under the local's name.
fn parameter_copy(src: &str, name: &str) -> Option<String> {
    let (params, body) = function_spans(src, name)?;
    let plist = &src[params.0..params.1];
    let lines: Vec<String> = src[body.0..body.1].split('\n').map(str::to_string).collect();
    for (i, l) in lines.iter().enumerate() {
        let Some((local, p)) = assignment(l) else { continue };
        if !is_ident(local) || !is_ident(p) || local == p {
            continue;
        }
        let Some(param) = plist.split(',').map(str::trim).find(|q| q.ends_with(p) && word_hits(q, p).len() == 1) else {
            continue;
        };
        let ptype = param[..param.len() - p.len()].replace(' ', "");
        let Some((d, ltype)) = declaration(&lines, local) else { continue };
        if ptype != ltype || ptype.is_empty() || uses(&lines, p) != vec![i] {
            continue;
        }
        if lines.iter().enumerate().any(|(n, x)| n != i && assignment(x).is_some_and(|(a, _)| a == local)) {
            continue;
        }
        let kept: Vec<String> = lines.iter().enumerate().filter(|(n, _)| *n != i && *n != d).map(|(_, x)| x.clone()).collect();
        let new_param = format!("{}{}", &param[..param.len() - p.len()], local);
        let new_plist = plist.replacen(param, &new_param, 1);
        return Some(format!("{}{}{}{}{}", &src[..params.0], new_plist, &src[params.1..body.0], kept.join("\n"), &src[body.1..]));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |t: Text, out: &mut Vec<(Text, Text)>| {
        if t != source && !out.iter().any(|(_, o)| *o == t) && out.len() < LIMIT {
            out.push((cs(FAMILY), t));
        }
    };
    let Some(counted) = counter_argument(&src, &fname) else { return out };
    let mut bases = vec![cs(&counted)];
    if let Some(p) = parameter_copy(&counted, &fname) {
        bases.insert(0, cs(&p));
    }
    // The combined children first: the counter is only right once the loops it counts are the game's.
    for base in &bases {
        for (_, looped) in guarded_goto_loop::variants(base, name) {
            if let Some(children) = loop_else_break::variants(&looped, name) {
                for (_, t) in children {
                    push(t, &mut out);
                }
            }
        }
    }
    for base in &bases {
        for (_, looped) in guarded_goto_loop::variants(base, name) {
            push(looped, &mut out);
        }
    }
    for base in bases {
        push(base, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_copy_counter_argument.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"void f8001FCF0(void *, s16, s32, s32);

void grid(void *arg0_in, s32 arg1) {
  void * arg0;
  s16 __repair_entry_var_a2;
    s16 temp_v0;
    s16 var_s0;
    s16 var_s3;
    s16 var_a2;
    s32 var_a2_1;
  arg0 = arg0_in;

    var_s3 = 0;
    M2C_FIELD(arg0, s16 *, 0x18) = (s16) (0x80 - arg1);
loop_1:
    var_s0 = 0;
    if (var_s3 < 2) {
        __repair_entry_var_a2 = var_a2;
        var_a2 = 0;
        __repair_rows: {
            f8001FCF0(arg0, var_s3, __repair_entry_var_a2, 0);
            temp_v0 = var_s0 + 1;
            var_s0 = temp_v0;
            var_a2_1 = var_s0 << 0x10;
        }
if (temp_v0 < 0xA0) goto __repair_rows;
        var_s3 += 1;
        goto loop_1;
    }
}
"#;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("grid")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn counter_replaces_the_uninitialised_copy() {
        let c = counter_argument(SAVED, "grid").unwrap();
        assert!(c.contains("f8001FCF0(arg0, var_s3, var_s0, 0);"));
        assert!(!c.contains("__repair_entry_var_a2"));
        assert!(!c.contains("var_a2"));
        assert!(!c.contains("<< 0x10"));
    }

    #[test]
    fn parameter_copy_is_the_parameter() {
        let c = parameter_copy(SAVED, "grid").unwrap();
        assert!(c.contains("void grid(void *arg0, s32 arg1)"));
        assert!(!c.contains("arg0_in"));
        assert!(!c.contains("void * arg0;"));
    }

    #[test]
    fn combined_child_has_the_game_loops() {
        let out = run(SAVED);
        let first = &out[0];
        assert!(first.contains("void grid(void *arg0, s32 arg1)"), "{first}");
        assert!(first.contains("f8001FCF0(arg0, var_s3, var_s0, 0);"), "{first}");
        assert!(first.contains("break;"), "{first}");
        assert!(first.contains("} while (temp_v0 < 0xA0);"), "{first}");
        assert!(!first.contains("goto"), "{first}");
    }

    #[test]
    fn copy_of_an_initialised_local_is_left_alone() {
        let set = SAVED.replace("    var_s3 = 0;\n", "    var_s3 = 0;\n    var_a2 = 3;\n");
        assert!(run(&set).is_empty());
    }

    #[test]
    fn no_shift_no_child() {
        let plain = SAVED.replace("            var_a2_1 = var_s0 << 0x10;\n", "");
        assert!(run(&plain).is_empty());
    }
}
