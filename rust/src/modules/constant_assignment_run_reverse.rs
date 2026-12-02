//! Rust-only repair: a run of locals set to one constant (`fb = 0xBE; fg = 0xBE; fr = 0xBE;`) and the chained
//! form (`fr = fg = fb = 0xFF;`) written in the other order, at every site of the function at once.
//!
//! The variables of such a run are usually read together much later (a colour packed at the end of the function), so
//! each one lives from its set in a `switch` arm to that read. Hypothesis (gcc-2.7.2 flow.c and global.c read, one
//! function measured): the variable set first in each arm lives a few insns longer, which lowers its
//! `floor_log2 (refs) * refs / live_length` priority, and global.c gives the long-lived, equal-ref locals their
//! registers in that order; reversing every run in every arm swaps which one is allocated first. One arm alone moves
//! nothing (the lengths are summed over the arms), which is why a one-statement search never finds it.
//!
//! The case: a gradient fill (KMC gcc 2.7.2 -O1, 1173 instructions) whose primitive-colour channels `fr`, `fg`, `fb`
//! had `$t2`/`$t4` exchanged: every run and every chain reversed together was exact for those rows (250 -> 240).
//!
//! Children: for each set of names, its runs and chains reversed together; then every run and chain, the runs alone and
//! the chains alone.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_assignment_run_reverse",
    families: &["constant_assignment_run_reverse"],
    needs: &["source", "name"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_assignment_run_reverse";

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_literal(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    if t.is_empty() {
        return false;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
        return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    let t = t.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L' || c == 'f' || c == 'F');
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') && t.chars().filter(|&c| c == '.').count() <= 1
}

/// `name = LIT;` on one line: (indent, name, literal).
fn single(line: &str) -> Option<(String, String, String)> {
    let body = line.trim_end();
    let stmt = body.trim_start();
    let indent = &body[..body.len() - stmt.len()];
    let stmt = stmt.strip_suffix(';')?;
    let parts: Vec<&str> = stmt.split('=').map(|p| p.trim()).collect();
    if parts.len() != 2 || !is_ident(parts[0]) || !is_literal(parts[1]) {
        return None;
    }
    Some((indent.to_string(), parts[0].to_string(), parts[1].to_string()))
}

/// `a = b = c = LIT;` on one line: (indent, names, literal).
fn chain(line: &str) -> Option<(String, Vec<String>, String)> {
    let body = line.trim_end();
    let stmt = body.trim_start();
    let indent = &body[..body.len() - stmt.len()];
    let stmt = stmt.strip_suffix(';')?;
    let parts: Vec<&str> = stmt.split('=').map(|p| p.trim()).collect();
    if parts.len() < 3 {
        return None;
    }
    let (names, lit) = parts.split_at(parts.len() - 1);
    if !is_literal(lit[0]) || !names.iter().all(|n| is_ident(n)) {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    if !names.iter().all(|n| seen.insert(*n)) {
        return None;
    }
    Some((indent.to_string(), names.iter().map(|s| s.to_string()).collect(), lit[0].to_string()))
}

fn key(names: &[String]) -> Vec<String> {
    let mut k = names.to_vec();
    k.sort();
    k
}

/// The body's lines with the runs and/or chains reversed; with `only`, just those over that set of names.
fn rewrite(lines: &[String], runs: bool, chains: bool, only: Option<&Vec<String>>) -> (Vec<String>, usize) {
    let mut out: Vec<String> = vec![];
    let mut changed = 0;
    let mut i = 0;
    while i < lines.len() {
        if chains {
            if let Some((indent, names, lit)) = chain(&lines[i]).filter(|(_, n, _)| only.map_or(true, |o| key(n) == *o)) {
                let rev: Vec<String> = names.iter().rev().cloned().collect();
                out.push(format!("{indent}{} = {lit};", rev.join(" = ")));
                changed += 1;
                i += 1;
                continue;
            }
        }
        if runs {
            if let Some((_, _, lit)) = single(&lines[i]) {
                let mut j = i;
                let mut names = std::collections::HashSet::new();
                while j < lines.len() {
                    match single(&lines[j]) {
                        Some((_, n, l)) if l == lit && names.insert(n.clone()) => j += 1,
                        _ => break,
                    }
                }
                let run_names: Vec<String> = (i..j).filter_map(|k| single(&lines[k]).map(|t| t.1)).collect();
                if j - i >= 2 {
                    if only.map_or(true, |o| key(&run_names) == *o) {
                        for k in (i..j).rev() {
                            out.push(lines[k].clone());
                        }
                        changed += 1;
                    } else {
                        out.extend(lines[i..j].iter().cloned());
                    }
                    i = j;
                    continue;
                }
            }
        }
        out.push(lines[i].clone());
        i += 1;
    }
    (out, changed)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let (start, end) = (part.opening + 1, part.end.saturating_sub(1));
    let body: String = source[start..end].iter().collect();
    let lines: Vec<String> = body.split('\n').map(|s| s.to_string()).collect();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    // Every set of names a run or a chain covers, in order of first appearance.
    let mut sets: Vec<Vec<String>> = vec![];
    let mut i = 0;
    while i < lines.len() {
        if let Some((_, names, _)) = chain(&lines[i]) {
            let k = key(&names);
            if !sets.contains(&k) {
                sets.push(k);
            }
        } else if let Some((_, _, lit)) = single(&lines[i]) {
            let mut j = i;
            let mut names = vec![];
            while j < lines.len() {
                match single(&lines[j]) {
                    Some((_, n, l)) if l == lit && !names.contains(&n) => {
                        names.push(n);
                        j += 1
                    }
                    _ => break,
                }
            }
            if j - i >= 2 {
                let k = key(&names);
                if !sets.contains(&k) {
                    sets.push(k);
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
    let mut plans: Vec<(bool, bool, Option<&Vec<String>>)> = sets.iter().map(|k| (true, true, Some(k))).collect();
    plans.extend([(true, true, None), (true, false, None), (false, true, None)]);
    for (runs, chains, only) in plans {
        let (new_lines, changed) = rewrite(&lines, runs, chains, only);
        if changed == 0 {
            continue;
        }
        let mut cand: Vec<char> = source[..start].to_vec();
        cand.extend(new_lines.join("\n").chars());
        cand.extend_from_slice(&source[end..]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_assignment_run_reverse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(v: &[char]) -> String {
        v.iter().collect()
    }

    const SWITCH: &str = "void func_80138CC0(Cmd **gfx)\n{\n    s32 fr, fg, fb;\n\n    switch (D_8006FB10) {\n    case 0:\n        fr = fg = fb = 0xFF;\n        break;\n    case 6:\n        fb = 0xBE;\n        fg = 0xBE;\n        fr = 0xBE;\n        break;\n    case 2:\n        fb = 0xA0;\n        fg = 0xA0;\n        fr = 0xA0;\n        break;\n    }\n    use((fr << 24) | (fg << 16) | (fb << 8));\n}\n";

    #[test]
    fn reverses_every_run_and_chain_together() {
        let res = variants(&cs(SWITCH), &cs("func_80138CC0"));
        // One set of names ({fb, fg, fr}); its child equals the all-items child, so 3 distinct children.
        assert_eq!(res.len(), 3);
        let all = st(&res[0].1);
        assert!(all.contains("        fb = fg = fr = 0xFF;\n"));
        assert!(all.contains("        fr = 0xBE;\n        fg = 0xBE;\n        fb = 0xBE;\n"));
        assert!(all.contains("        fr = 0xA0;\n        fg = 0xA0;\n        fb = 0xA0;\n"));
        // The read at the end is untouched.
        assert!(all.contains("use((fr << 24) | (fg << 16) | (fb << 8));"));
        assert_eq!(st(&res[0].0), FAMILY);
    }

    #[test]
    fn one_child_per_set_of_names() {
        let src = "void f(void)\n{\n    s32 fr, fg, fb;\n    f32 r1, g1;\n    r1 = 0.0f;\n    g1 = 0.0f;\n    fb = 1;\n    fg = 1;\n    fr = 1;\n    use(fr, fg, fb, r1, g1);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.iter().any(|(_, t)| st(t).contains("    r1 = 0.0f;\n    g1 = 0.0f;\n    fr = 1;\n    fg = 1;\n    fb = 1;\n")));
        assert!(res.iter().any(|(_, t)| st(t).contains("    g1 = 0.0f;\n    r1 = 0.0f;\n    fb = 1;\n")));
    }

    #[test]
    fn leaves_runs_of_different_constants_alone() {
        let src = "void f(void)\n{\n    s32 a, b;\n    a = 1;\n    b = 2;\n    use(a, b);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
