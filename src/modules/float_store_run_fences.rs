//! A negated float stored right after its source, kept in the source's register by one-shot fences around the store
//! runs, with the float zero and a repeated float global held in locals set between them.
//!
//! KMC GCC 2.7.2 (`-G0 -mips3 -mgp32 -mfp32 -O2`), a 59-instruction N64 matrix builder: `s = sin(x); c = cos(x);
//! p->m28 = c; p->m14 = c; p->m18 = s; n = -s; p->m24 = n; p->m1C = n; p->m3C = G; ...; p->m38 = z; ...` with
//! `f32 z = 0.0f;` at its declaration. The target negates in place (`swc1 $f20, 0x18; neg.s $f20, $f20`), loads the
//! zero into `$f0` once the cosine's last store is done and the global into `$f2` before the stores. Hypothesis, from
//! local-alloc.c `combine_regs`: the negation ties to its operand only when the operand dies there, and the first
//! scheduler had lifted `neg.s` above the `s` store, so the operand was still live; a fence around that store keeps it
//! first. The zero set after a fence closing the cosine's run reuses the cosine's register, and the global read once into
//! a local ahead of the runs is loaded before them. Each piece alone scores worse or the same (210 -> 515, 260, 90, 60);
//! together they are exact (210 -> 0), so this family offers them as one child.
use super::integer_repair_support::view;
use super::cs;

const FAMILY: &str = "float_store_run_fences";

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 177,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `lhs = rhs;` on one line with no braces: `(lhs, rhs)`, both trimmed.
fn assignment(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.contains('{') || t.contains('}') || !t.ends_with(';') {
        return None;
    }
    let t = &t[..t.len() - 1];
    let eq = t.find('=')?;
    let (lhs, rhs) = (t[..eq].trim(), t[eq + 1..].trim());
    if lhs.is_empty() || rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    Some((lhs, rhs))
}

/// A store through memory (a field, an element or a dereference), not a plain local.
fn store(line: &str) -> Option<(&str, &str)> {
    let (lhs, rhs) = assignment(line)?;
    (lhs.contains("->") || lhs.contains('[') || lhs.starts_with('*') || lhs.contains('.')).then_some((lhs, rhs))
}

fn fresh(text: &str, stem: &str) -> String {
    let mut name = stem.to_string();
    while text.contains(&name) {
        name.push('_');
    }
    name
}

/// The float zero declared with its value: `(line, name)`.
fn zero_declaration(lines: &[String]) -> Option<(usize, String)> {
    lines.iter().enumerate().find_map(|(i, line)| {
        let t = line.trim();
        let rest = t.strip_prefix("f32 ").or_else(|| t.strip_prefix("float "))?;
        let (name, value) = rest.strip_suffix(';')?.split_once('=')?;
        let (name, value) = (name.trim(), value.trim());
        (is_ident(name) && matches!(value, "0.0f" | "0.0F" | "0.0" | "0.f")).then(|| (i, name.to_string()))
    })
}

/// A float global read through `(f32) G` at least twice: `G`.
fn repeated_global(body: &str) -> Option<String> {
    let mut counts: Vec<(String, usize)> = vec![];
    let mut rest = body;
    while let Some(at) = rest.find("(f32) ") {
        let after = &rest[at + 6..];
        let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let next = after[name.len()..].trim_start();
        if is_ident(&name) && next.starts_with(';') {
            match counts.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 += 1,
                None => counts.push((name.clone(), 1)),
            }
        }
        rest = &after[name.len()..];
    }
    counts.into_iter().find(|(_, n)| *n >= 2).map(|(name, _)| name)
}

fn child(source: &str, name: &str) -> Option<String> {
    let chars = cs(source);
    let part = view(&chars, &cs(name))?;
    let base = part.opening + 1;
    let end = part.end.checked_sub(1)?;
    let body: String = chars[base..end].iter().collect();
    // Comments would be blanked in `clean` but not here: only plain bodies.
    if part.body().iter().collect::<String>() != body {
        return None;
    }
    let mut lines: Vec<String> = body.split('\n').map(str::to_string).collect();
    let (zero_at, zero) = zero_declaration(&lines)?;
    // `n = -s;` whose line before stores `s`, followed by stores of `n`.
    let negation = (1..lines.len()).find(|&i| {
        let Some((n, rhs)) = assignment(&lines[i]) else { return false };
        let Some(s) = rhs.strip_prefix('-').map(str::trim) else { return false };
        is_ident(n)
            && is_ident(s)
            && store(&lines[i - 1]).is_some_and(|(_, v)| v == s)
            && lines.get(i + 1).and_then(|l| store(l)).is_some_and(|(_, v)| v == n)
    })?;
    let single = negation - 1;
    let n = assignment(&lines[negation])?.0.to_string();
    let mut after = negation + 1;
    while lines.get(after).and_then(|l| store(l)).is_some_and(|(_, v)| v == n) {
        after += 1;
    }
    // The run of other stores before the source's store.
    let mut run = single;
    while run > 0 && store(&lines[run - 1]).is_some_and(|(_, v)| !v.contains(zero.as_str())) {
        run -= 1;
    }
    if run == single || zero_at >= run {
        return None;
    }
    let indent: String = lines[run].chars().take_while(|c| c.is_whitespace()).collect();
    let global = repeated_global(&body);
    let holder = fresh(source, "held_global");
    let mut out: Vec<String> = vec![];
    for (i, line) in lines.iter_mut().enumerate() {
        if i == zero_at {
            *line = line.replacen(" = 0.0f", "", 1).replacen(" =0.0f", "", 1);
            let t = line.trim().to_string();
            if t.contains('=') {
                // `0.0`, `0.f`, ...: cut at the `=`.
                let cut = line.find('=').unwrap();
                *line = format!("{};", line[..cut].trim_end());
            }
        }
        if let Some(g) = &global {
            *line = line.replace(&format!("(f32) {g}"), &holder);
        }
        if i == run {
            if let Some(g) = &global {
                out.push(format!("{indent}{holder} = {g};"));
            }
            out.push(format!("{indent}do {{"));
        }
        out.push(line.clone());
        if i == single - 1 {
            out.push(format!("{indent}}} while (0);"));
            out.push(format!("{indent}{zero} = 0.0f;"));
            out.push(format!("{indent}do {{"));
        }
        if i == single {
            out.push(format!("{indent}}} while (0);"));
        }
        if i + 1 == after {
            out.push(format!("{indent}do {{ }} while (0);"));
        }
    }
    let mut text = out.join("\n");
    if global.is_some() {
        // Declare the holder at the top of the body.
        let newline = text.find('\n').map_or(0, |i| i + 1);
        text.insert_str(newline, &format!("{indent}f32 {holder};\n"));
    }
    let prefix: String = chars[..base].iter().collect();
    let suffix: String = chars[end..].iter().collect();
    Some(format!("{prefix}{text}{suffix}"))
}

/// `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let source: String = source.iter().collect();
    let name: String = name.iter().collect();
    child(&source, &name).map(|c| vec![(cs(FAMILY), cs(&c))]).unwrap_or_default()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_store_run_fences.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void g(f32 a, Rec *p) {\n    f32 z = 0.0f;\n    f32 s;\n    f32 n;\n    f32 c;\n\n    s = (f32) sinx(a);\n    c = (f32) cosx(a);\n    p->m28 = c;\n    p->m14 = c;\n    p->m18 = s;\n    n = -s;\n    p->m24 = n;\n    p->m1C = n;\n    p->m3C = (f32) G;\n    p->m2C = (f32) G;\n    p->m38 = z;\n    p->m34 = z;\n}\n";

    fn texts(source: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("g")).iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn fences_the_runs_and_holds_the_zero_and_the_global() {
        let out = texts(SOURCE);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, FAMILY);
        let expected = "void g(f32 a, Rec *p) {\n    f32 held_global;\n    f32 z;\n    f32 s;\n    f32 n;\n    f32 c;\n\n    s = (f32) sinx(a);\n    c = (f32) cosx(a);\n    held_global = G;\n    do {\n    p->m28 = c;\n    p->m14 = c;\n    } while (0);\n    z = 0.0f;\n    do {\n    p->m18 = s;\n    } while (0);\n    n = -s;\n    p->m24 = n;\n    p->m1C = n;\n    do { } while (0);\n    p->m3C = held_global;\n    p->m2C = held_global;\n    p->m38 = z;\n    p->m34 = z;\n}\n";
        assert_eq!(out[0].1, expected);
    }

    #[test]
    fn without_a_repeated_global_only_the_fences_and_zero() {
        let out = texts(&SOURCE.replace("p->m2C = (f32) G;\n", ""));
        assert_eq!(out.len(), 1);
        assert!(!out[0].1.contains("held_global"), "{}", out[0].1);
        assert!(out[0].1.contains("    } while (0);\n    z = 0.0f;\n    do {\n    p->m18 = s;\n"), "{}", out[0].1);
    }

    #[test]
    fn needs_the_negation_after_its_store_and_a_zero_local() {
        assert!(texts(&SOURCE.replace("f32 z = 0.0f;", "f32 z;")).is_empty());
        assert!(texts(&SOURCE.replace("    p->m18 = s;\n    n = -s;\n", "    n = -s;\n    p->m18 = s;\n")).is_empty());
        assert!(texts(&SOURCE.replace("n = -s;", "n = s;")).is_empty());
    }
}
