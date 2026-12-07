//! A counter loaded into a temporary, stepped, stored back and tested through the temporary
//! (`t = LV; t = t + 1; LV = t; if (t > 0)`, m2c's spelling) written as the step inside the test (`if (++LV > 0)`),
//! or as an in-place step tested by re-reading the place (`LV += 1; if (LV > 0)`).
//!
//! Why (a hypothesis read from the output, not traced in the compiler): IDO gives the loaded value and the stepped
//! value separate registers (`lw $t8; addiu $t9,$t8,1; sw $t9`) when the source steps the place in place, but keeps
//! one register for both (`lw $v0; addiu $v0,$v0,1`) when m2c's temporary is stepped and reassigned.
//!
//! Case: a 64-instruction IDO 7.1 -O2 N64 function ending in a frame counter: `if (++*(s32 *)(p + 0xF8) > 0)`
//! closed its last four register rows (20 -> 0); the re-read form scored 0 too. The temporary's declaration stays
//! (IDO gives every declared local a stack slot), and a second child drops it.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "load_step_store_test",
    families: &["load_step_store_test"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "load_step_store_test";
const MAX_CHILDREN: usize = 16;
const COMPARES: [&str; 6] = ["==", "!=", "<=", ">=", "<", ">"];

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_ascii_alphabetic() || c == '_') && it.all(is_ident)
}

fn number(s: &str) -> bool {
    let s = s.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit())
    } else {
        !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
    }
}

/// Whole-word occurrences of `word` in `text`.
fn count_word(text: &str, word: &str) -> usize {
    let t: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    let mut n = 0;
    let mut i = 0;
    while i + w.len() <= t.len() {
        if t[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(t[i - 1]))
            && (i + w.len() == t.len() || !is_ident(t[i + w.len()]))
        {
            n += 1;
            i += w.len();
        } else {
            i += 1;
        }
    }
    n
}

/// `a = b;` as (a, b), both trimmed; None for compound assignments and comparisons.
fn assign(line: &str) -> Option<(String, String)> {
    let line = line.trim().strip_suffix(';')?;
    let chars: Vec<char> = line.chars().collect();
    let at = (0..chars.len()).find(|&i| {
        chars[i] == '='
            && chars.get(i + 1) != Some(&'=')
            && (i == 0 || !"=!<>+-*/%&|^".contains(chars[i - 1]))
    })?;
    let lhs: String = chars[..at].iter().collect::<String>().trim().to_string();
    let rhs: String = chars[at + 1..].iter().collect::<String>().trim().to_string();
    if lhs.is_empty() || rhs.is_empty() || rhs.contains(';') {
        return None;
    }
    Some((lhs, rhs))
}

/// The step `t = t + K`, `t = t - K`, `t += K`, `t -= K`, `t++`, `t--` as a signed amount text ("+1", "-4").
fn step(line: &str, t: &str) -> Option<(char, String)> {
    let l: String = line.trim().chars().filter(|c| !c.is_whitespace()).collect();
    let l = l.strip_suffix(';')?;
    if l == format!("{t}++") || l == format!("++{t}") {
        return Some(('+', "1".into()));
    }
    if l == format!("{t}--") || l == format!("--{t}") {
        return Some(('-', "1".into()));
    }
    for op in ['+', '-'] {
        for form in [format!("{t}{op}="), format!("{t}={t}{op}")] {
            if let Some(k) = l.strip_prefix(&form) {
                if number(k) {
                    return Some((op, k.to_string()));
                }
            }
        }
    }
    None
}

/// `if (t CMP rhs)` (the rest of the line after the condition kept) as (indent+`if (`, CMP, rhs, rest).
fn test(line: &str, t: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    let inner = trimmed.strip_prefix("if")?.trim_start().strip_prefix('(')?.trim_start();
    let after = inner.strip_prefix(t)?;
    if after.starts_with(is_ident) {
        return None;
    }
    let after = after.trim_start();
    let cmp = COMPARES.iter().find(|c| after.starts_with(**c))?;
    let rest = &after[cmp.len()..];
    let close = rest.find(')')?;
    let rhs = rest[..close].trim();
    if rhs.is_empty() || rhs.contains('(') || count_word(rhs, t) > 0 {
        return None;
    }
    Some((format!("{indent}if ("), format!("{cmp} {rhs}"), rest[close..].to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let head: String = source[..fs].iter().collect();
    let body: String = source[fs..fe].iter().collect();
    let tail: String = source[fe..].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out = Vec::new();
    for i in 0..lines.len() {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        // `t = LV;` + step, or the single `t = LV + K;`.
        let Some((t, load)) = assign(lines[i]) else { continue };
        if !ident(&t) || count_word(&load, &t) > 0 {
            continue;
        }
        let (lv, op, k, next) = if let Some((op, k)) = lines.get(i + 1).and_then(|l| step(l, &t)) {
            (load.clone(), op, k, i + 2)
        } else {
            let compact: String = load.chars().filter(|c| !c.is_whitespace()).collect();
            let Some(pos) = compact.rfind(['+', '-']) else { continue };
            let (k, op) = (&compact[pos + 1..], compact.as_bytes()[pos] as char);
            if !number(k) || pos == 0 {
                continue;
            }
            let lv = load[..load.rfind(op).unwrap()].trim().to_string();
            (lv, op, k.to_string(), i + 1)
        };
        if lv.is_empty() || count_word(&lv, &t) > 0 || lv.contains('(') && !lv.starts_with('*') {
            continue;
        }
        // `LV = t;`
        let Some((store, back)) = lines.get(next).and_then(|l| assign(l)) else { continue };
        let norm = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        if back != t || norm(&store) != norm(&lv) {
            continue;
        }
        let Some((open, cmp, rest)) = lines.get(next + 1).and_then(|l| test(l, &t)) else { continue };
        // t must be dead after the test: its only uses are these four lines and its declaration.
        let used: usize = lines[i..=next + 1].iter().map(|l| count_word(l, &t)).sum();
        let decl = lines.iter().position(|l| {
            let s = l.trim();
            s.ends_with(';') && count_word(s, &t) == 1 && !s.contains('=') && s.split_whitespace().count() >= 2
        });
        if count_word(&body, &t) != used + usize::from(decl.is_some()) {
            continue;
        }
        let indent = &lines[i][..lines[i].len() - lines[i].trim_start().len()];
        let place = if lv.starts_with('*') { format!("({lv})") } else { lv.clone() };
        let stepped = if k == "1" {
            format!("{op}{op}{place}")
        } else {
            format!("({place} {op}= {k})")
        };
        let folded = vec![format!("{open}{stepped} {cmp}{rest}")];
        let reread = vec![
            if k == "1" { format!("{indent}{place}{op}{op};") } else { format!("{indent}{place} {op}= {k};") },
            format!("{open}{place} {cmp}{rest}"),
        ];
        for keep_decl in [true, false] {
            if !keep_decl && decl.is_none() {
                continue;
            }
            for repl in [&folded, &reread] {
                let mut new_lines: Vec<String> = Vec::new();
                for (j, l) in lines.iter().enumerate() {
                    if j == i {
                        new_lines.extend(repl.iter().cloned());
                    } else if (i < j && j <= next + 1) || (!keep_decl && Some(j) == decl) {
                        continue;
                    } else {
                        new_lines.push(l.to_string());
                    }
                }
                let child = format!("{head}{}{tail}", new_lines.join("\n"));
                if child != text {
                    out.push((cs(FAMILY), child.chars().collect()));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_step_store_test.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = concat!(
        "void f(void *arg0, f32 arg1) {\n    s32 temp_t9;\n\n    g();\n",
        "    temp_t9 = *(s32 *)((u8 *)arg0 + 0xF8);\n    temp_t9 = temp_t9 + 1;\n",
        "    *(s32 *)((u8 *)arg0 + 0xF8) = temp_t9;\n",
        "    if (temp_t9 > 0) {\n        *(f32 *)((u8 *)arg0 + 0xF4) = arg1;\n    }\n}\n"
    );

    #[test]
    fn folds_the_step_into_the_test() {
        let out = texts(SRC);
        assert_eq!(out.len(), 4, "{out:?}");
        assert!(out[0].contains("    if (++(*(s32 *)((u8 *)arg0 + 0xF8)) > 0) {"), "{}", out[0]);
        assert!(out[0].contains("s32 temp_t9;"));
        assert!(!out[0].contains("temp_t9 ="));
        assert!(out[1].contains("    (*(s32 *)((u8 *)arg0 + 0xF8))++;\n    if ((*(s32 *)((u8 *)arg0 + 0xF8)) > 0) {"), "{}", out[1]);
        assert!(!out[2].contains("temp_t9"));
    }

    #[test]
    fn single_line_load_and_other_amounts() {
        let src = "void f(struct S *p) {\n    s32 t;\n    t = p->count - 4;\n    p->count = t;\n    if (t == 0) {\n        h();\n    }\n}\n";
        let out = texts(src);
        assert!(out[0].contains("if ((p->count -= 4) == 0) {"), "{}", out[0]);
        assert!(out[1].contains("p->count -= 4;\n    if (p->count == 0) {"), "{}", out[1]);
    }

    #[test]
    fn leaves_a_temporary_read_later_alone() {
        let src = "void f(struct S *p) {\n    s32 t;\n    t = p->n;\n    t = t + 1;\n    p->n = t;\n    if (t > 0) {\n        h(t);\n    }\n}\n";
        assert!(texts(src).is_empty());
    }
}
