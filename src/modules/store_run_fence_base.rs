//! A straight run of stores to globals in which one global array gets a nonzero constant
//! (`A[2] = 0xFF; A[1] = 0; .. A[0] = 0;` among scalar stores): name the array's address and the constant in
//! locals set at the head of the run, and close part of the run in `do { } while (0);`.
//!
//! SN64 GCC 2.8.1 (sched.c, hypothesis from the -dS dumps): the first insn after a loop note depends on every
//! register set before it, so the `lui`/`addiu` of the array and the `li` of the constant only become ready when the
//! store that opens the fence is scheduled; as single-set births they are then launched together, ahead of that
//! store, in source order. Without the fence each is launched right before its own first use. A global copied
//! after the run (`G = H;`) can also read `H` into a block local before the run's last store, which puts `H`'s
//! `lui` ahead of that store. One 37-instruction frame-reset function went 200 -> 120 -> 60 -> 0 with the three
//! pieces together; no one of them alone beat 200.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "store_run_fence_base";
const MAX_RUN: usize = 14;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 170,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
struct Store {
    target: String,
    index: Option<String>,
    value: String,
}

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_literal(word: &str) -> bool {
    let w = word.trim_start_matches('-');
    !w.is_empty()
        && (w.chars().all(|c| c.is_ascii_digit())
            || (w.len() > 2 && (w.starts_with("0x") || w.starts_with("0X")) && w[2..].chars().all(|c| c.is_ascii_hexdigit())))
}

fn literal_value(word: &str) -> Option<i64> {
    let (neg, w) = match word.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, word),
    };
    let v = if let Some(hex) = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else {
        w.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// `X = v;` or `X[k] = v;` with a constant `k` and a literal or identifier `v`, one statement on the line.
fn parse_store(line: &str) -> Option<Store> {
    let text = line.trim().strip_suffix(';')?;
    if text.contains(';') || text.contains("==") {
        return None;
    }
    let (left, right) = text.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.ends_with(|c| "+-*/%&|^<>!".contains(c)) || !(is_literal(right) || is_ident(right)) {
        return None;
    }
    if let Some((name, rest)) = left.split_once('[') {
        let index = rest.strip_suffix(']')?.trim();
        if !is_ident(name.trim()) || !is_literal(index) {
            return None;
        }
        return Some(Store { target: name.trim().into(), index: Some(index.into()), value: right.into() });
    }
    is_ident(left).then(|| Store { target: left.into(), index: None, value: right.into() })
}

fn word_in(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find(word) {
        let start = from + found;
        let end = start + word.len();
        let before = start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let after = end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

fn fresh(body: &str, base: &str) -> String {
    let mut name = base.to_string();
    let mut n = 0;
    while word_in(body, &name) {
        n += 1;
        name = format!("{base}{n}");
    }
    name
}

/// One simple store per line: a line holding several (`a = 0; b = 0;`) is split at its semicolons.
fn one_store_per_line(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let mut changed = false;
    let lines: Vec<String> = original
        .split('\n')
        .map(|line| {
            let pieces: Vec<&str> = line.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
            if pieces.len() > 1 && line.trim_end().ends_with(';') && pieces.iter().all(|p| parse_store(&format!("{p};")).is_some()) {
                changed = true;
                let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
                pieces.iter().map(|p| format!("{indent}{p};")).collect::<Vec<_>>().join("\n")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !changed {
        return None;
    }
    let mut out: Vec<char> = source[..part.opening + 1].to_vec();
    out.extend(lines.join("\n").chars());
    out.extend(source[part.end - 1..].iter());
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let split = one_store_per_line(source, name);
    let source: &[char] = split.as_deref().unwrap_or(source);
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body: String = part.body().iter().collect();
    if word_in(&body, "goto") || word_in(&body, "volatile") || word_in(&body, "asm") {
        return vec![];
    }
    // the original text of the body, line by line (the view blanks comments; keep its line structure)
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let stores: Vec<Option<Store>> = clean.iter().map(|l| parse_store(l)).collect();
    // the first declaration-free line, where locals can be declared
    let decl_at = clean
        .iter()
        .position(|l| !l.trim().is_empty() && l.trim() != "{")
        .unwrap_or(0);
    let mut output = Vec::new();
    let mut i = 0;
    while i < stores.len() {
        if stores[i].is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < stores.len() && stores[i].is_some() {
            i += 1;
        }
        let end = i; // exclusive
        let run: Vec<&Store> = stores[start..end].iter().map(|s| s.as_ref().unwrap()).collect();
        if run.len() < 4 || run.len() > MAX_RUN {
            continue;
        }
        // the array: indexed stores with literal values, one nonzero, all to one name not declared in the body
        let mut arrays: Vec<String> = run.iter().filter(|s| s.index.is_some()).map(|s| s.target.clone()).collect();
        arrays.dedup();
        for array in arrays {
            let uses: Vec<&&Store> = run.iter().filter(|s| s.target == array && s.index.is_some()).collect();
            if uses.len() < 2 || uses.iter().any(|s| !is_literal(&s.value)) {
                continue;
            }
            let nonzero: Vec<&&&Store> = uses.iter().filter(|s| literal_value(&s.value) != Some(0)).collect();
            if nonzero.len() != 1
                || clean.iter().any(|l| {
                    let t = l.trim();
                    !parse_store(t).is_some() && word_in(t, &array) && t.contains(&format!("{array}["))
                        && !t.contains('=')
                })
            {
                continue;
            }
            let constant = nonzero[0].value.clone();
            let pointer = fresh(&body, "base");
            let value = fresh(&body, "value");
            let indent: String = lines[start].chars().take_while(|c| c.is_whitespace()).collect();
            let rewritten: Vec<String> = (start..end)
                .map(|k| {
                    let s = stores[k].as_ref().unwrap();
                    if s.target == array && s.index.is_some() {
                        let v = if s.value == constant { value.clone() } else { s.value.clone() };
                        format!("{indent}{pointer}[{}] = {v};", s.index.as_ref().unwrap())
                    } else {
                        lines[k].to_string()
                    }
                })
                .collect();
            // a following `G = H;` copy of one global into another, read into a block local before the last store
            let tail = clean
                .get(end)
                .and_then(|l| parse_store(l))
                .filter(|s| s.index.is_none() && is_ident(&s.value));
            let last_is_copy = run.last().map(|s| s.index.is_none() && is_ident(&s.value)).unwrap_or(false);
            let n = rewritten.len();
            let body_end = if last_is_copy { n - 1 } else { n };
            let copy = if last_is_copy { stores[end - 1].clone() } else { tail.clone() };
            let copy_line = if last_is_copy { Some(end - 1) } else if tail.is_some() { Some(end) } else { None };
            for open in 0..body_end {
                for close in open + 1..=body_end {
                    for with_tail in [false, true] {
                        if with_tail && (copy.is_none() || close == body_end) {
                            continue;
                        }
                        let mut out: Vec<String> = Vec::new();
                        out.push(format!("{indent}{pointer} = {array};"));
                        out.push(format!("{indent}{value} = {constant};"));
                        for (k, line) in rewritten[..body_end].iter().enumerate() {
                            if k == open {
                                out.push(format!("{indent}do {{"));
                            }
                            if with_tail && k == body_end - 1 {
                                let c = copy.as_ref().unwrap();
                                if close == k {
                                    out.push(format!("{indent}}} while (0);"));
                                }
                                out.push(format!(
                                    "{indent}{{ __typeof__({}) held = {}; {} {} = held; }}",
                                    c.value,
                                    c.value,
                                    line.trim(),
                                    c.target
                                ));
                                continue;
                            }
                            if k == close {
                                out.push(format!("{indent}}} while (0);"));
                            }
                            out.push(line.clone());
                        }
                        if !with_tail && close == body_end {
                            out.push(format!("{indent}}} while (0);"));
                        }
                        let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
                        let mut replace_end = end;
                        if with_tail {
                            if let Some(line) = copy_line {
                                replace_end = replace_end.max(line + 1);
                            }
                        } else if last_is_copy {
                            out.push(lines[end - 1].to_string());
                        }
                        all.splice(start..replace_end, out);
                        let declaration = format!(
                            "{indent}__typeof__({array}[0]) *{pointer};\n{indent}__typeof__({array}[0]) {value};"
                        );
                        all.insert(decl_at, declaration);
                        let new_body = all.join("\n");
                        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
                        child.extend(new_body.chars());
                        child.extend(source[part.end - 1..].iter());
                        output.push((cs(FAMILY), child));
                    }
                }
            }
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_run_fence_base.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(s32 arg0) {\n    D_1 = -1;\n    if (arg0 != 0) {\n        cnt = 1000;\n    } else {\n        cnt = 2500;\n    }\n    a = 0;\n    b = 0;\n    c = 0;\n    d = 0;\n    rgb[2] = 0xFF;\n    rgb[1] = 0;\n    e = 0;\n    rgb[0] = 0;\n    st[1] = 0;\n    st[0] = 0;\n    base_cnt = cnt;\n}\n";

    #[test]
    fn offers_the_fenced_run_with_the_held_copy() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert!(!children.is_empty());
        let texts: Vec<String> = children.iter().map(|(_, c)| c.iter().collect()).collect();
        let wanted = texts.iter().find(|t| {
            t.contains("base = rgb;\n    value = 0xFF;\n    a = 0;\n    b = 0;\n    c = 0;\n    do {\n    d = 0;\n    base[2] = value;")
                && t.contains("base[0] = 0;\n    st[1] = 0;\n    } while (0);\n    { __typeof__(cnt) held = cnt; st[0] = 0; base_cnt = held; }\n}")
        });
        assert!(wanted.is_some(), "{}", texts.join("\n-----\n"));
        assert!(texts.iter().all(|t| t.contains("__typeof__(rgb[0]) *base;")));
    }

    #[test]
    fn splits_lines_of_several_stores() {
        let packed = SOURCE.replace("    a = 0;\n    b = 0;\n", "    a = 0; b = 0;\n");
        let texts: Vec<String> = variants(&cs(&packed), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains("    a = 0;\n    b = 0;\n    c = 0;\n    do {")));
    }

    #[test]
    fn declines_without_a_constant_array_run() {
        for source in [
            SOURCE.replace("rgb[2] = 0xFF;", "rgb[2] = 0;"),
            SOURCE.replace("    rgb[1] = 0;\n", "    rgb[1] = 7;\n"),
            SOURCE.replace("    a = 0;\n", "    goto out;\n"),
            SOURCE.replace("    rgb[2] = 0xFF;\n    rgb[1] = 0;\n    e = 0;\n    rgb[0] = 0;\n", ""),
        ] {
            assert!(variants(&cs(&source), &cs("f")).is_empty(), "{source}");
        }
    }
}
