//! A temporary computed, stored into a global, then read again: written as the store itself with the later uses
//! reading the global back.
//!
//! m2c writes `t = G * K + C; G = t; r = (t >> 16) & 0x7FFF;` for a random-number step. Under IDO 5.3 the original
//! `G = G * K + C; r = (G >> 16) & 0x7FFF;` gives the read-back its own register chain (`srl $t9` then `andi $v0`),
//! which the temporary's form never reaches (an N64 LCG helper: 45 -> 0, together with a separate statement for the
//! masked value). Hypothesis, not read from the compiler's source: IDO keeps the stored value's register for the
//! global's re-read and allocates the shift's result to a fresh temporary.
//!
//! Only straight-line statements: nothing between the temporary's assignment and its store may read or write the
//! global or the temporary or call anything, and nothing after the store until the temporary's last use may call a
//! function or assign either name, so the read-back sees the value the temporary held.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_global_readback",
    families: &["stored_global_readback"],
    needs: &["source", "name"],
    order: 1506,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stored_global_readback";

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if is_ident_start(c)) && it.all(is_ident)
}

/// `name = rhs;` on one line: (indent, name, rhs).
fn assignment(line: &str) -> Option<(&str, &str, &str)> {
    let body = line.trim_end();
    let indent = &line[..line.len() - line.trim_start().len()];
    let stmt = body.trim_start().strip_suffix(';')?;
    let eq = stmt.find('=')?;
    let (lhs, rhs) = (stmt[..eq].trim(), stmt[eq + 1..].trim());
    if !ident(lhs) || rhs.is_empty() || rhs.starts_with('=') || rhs.contains(';') {
        return None;
    }
    Some((indent, lhs, rhs))
}

/// Byte offsets of whole-word occurrences of `word` in `text`.
fn words(text: &str, word: &str) -> Vec<usize> {
    let b: Vec<char> = text.chars().collect();
    let w: Vec<char> = word.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= b.len() {
        if b[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(b[i - 1]))
            && (i + w.len() == b.len() || !is_ident(b[i + w.len()]))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

fn replace_word(text: &str, word: &str, by: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut last = 0;
    for at in words(text, word) {
        out.extend(&chars[last..at]);
        out.push_str(by);
        last = at + word.chars().count();
    }
    out.extend(&chars[last..]);
    out
}

/// A call (`f(`) that is not a cast or `sizeof`.
fn calls(text: &str) -> bool {
    let c: Vec<char> = text.chars().collect();
    for i in 0..c.len() {
        if c[i] != '(' {
            continue;
        }
        let mut j = i;
        while j > 0 && c[j - 1] == ' ' {
            j -= 1;
        }
        let end = j;
        while j > 0 && is_ident(c[j - 1]) {
            j -= 1;
        }
        let name: String = c[j..end].iter().collect();
        if !name.is_empty() && !["if", "while", "for", "switch", "return", "sizeof"].contains(&name.as_str()) {
            return true;
        }
    }
    false
}

/// Whether `name` is assigned (not compared) anywhere in `text`.
fn assigned(text: &str, name: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let n = name.chars().count();
    words(text, name).into_iter().any(|at| {
        let mut k = at + n;
        while k < chars.len() && chars[k] == ' ' {
            k += 1;
        }
        let before_inc = at >= 2 && (chars[at - 2..at] == ['+', '+'] || chars[at - 2..at] == ['-', '-']);
        let next = chars.get(k).copied();
        let after = chars.get(k + 1).copied();
        before_inc
            || (next == Some('=') && after != Some('='))
            || (matches!(next, Some('+' | '-' | '*' | '/' | '|' | '&' | '^' | '%')) && after == Some('='))
            || (matches!(next, Some('+')) && after == Some('+'))
            || (matches!(next, Some('-')) && after == Some('-'))
            || (matches!(next, Some('<' | '>')) && after == next && chars.get(k + 2) == Some(&'='))
    })
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for i in 0..lines.len() {
        let Some((indent, temp, rhs)) = assignment(lines[i]) else { continue };
        if !words(rhs, temp).is_empty() {
            continue;
        }
        for j in i + 1..lines.len() {
            let Some((_, global, value)) = assignment(lines[j]) else { continue };
            if value != temp || global == temp {
                continue;
            }
            let between: String = lines[i + 1..j].concat();
            if !words(&between, temp).is_empty() || !words(&between, global).is_empty() || calls(&between) {
                break;
            }
            let rest: String = lines[j + 1..].concat();
            let uses = words(&rest, temp);
            let Some(&last) = uses.last() else { break };
            let upto: String = rest.chars().take(last).collect();
            if calls(&upto) || assigned(&upto, temp) || assigned(&upto, global) || calls(rhs) {
                break;
            }
            let tail: String = rest.chars().skip(last).collect();
            let rest = format!("{}{}", replace_word(&upto, temp, global), replace_word_first(&tail, temp, global));
            let head: String = lines[..i].concat();
            let newline = if lines[i].ends_with('\n') { "\n" } else { "" };
            let joined = format!("{head}{indent}{global} = {rhs};{newline}{between}{rest}");
            if !out.iter().any(|(_, t)| t.iter().collect::<String>() == joined) {
                out.push((cs(FAMILY), cs(&joined)));
            }
            // The temporary's declaration, now unused, taken out too.
            if words(&joined, temp).len() == 1 {
                let dropped: String = joined
                    .split_inclusive('\n')
                    .filter(|l| {
                        let t = l.trim();
                        !(t.ends_with(';') && words(t, temp).len() == 1 && !t.contains('=') && t.split_whitespace().count() >= 2)
                    })
                    .collect();
                if dropped != joined {
                    out.push((cs(FAMILY), cs(&dropped)));
                }
            }
            break;
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

/// The first whole-word occurrence of `word` replaced (the temporary's last use).
fn replace_word_first(text: &str, word: &str, by: &str) -> String {
    match words(text, word).first() {
        Some(&at) => {
            let chars: Vec<char> = text.chars().collect();
            let mut s: String = chars[..at].iter().collect();
            s.push_str(by);
            s.extend(&chars[at + word.chars().count()..]);
            s
        }
        None => text.to_string(),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_global_readback.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LCG: &str = "f32 f(void)\n{\n  u32 temp_t8;\n  u32 r;\n  temp_t8 = D_80250900 * 0x41C64E6D + 0x3039;\n  D_80250900 = temp_t8;\n  r = (temp_t8 >> 0x10) & 0x7FFF;\n  return r / D_802553B4;\n}\n";

    #[test]
    fn stores_the_step_and_reads_the_global_back() {
        let res = variants(&cs(LCG), &cs("f"));
        let texts: Vec<String> = res.iter().map(|(_, t)| t.iter().collect()).collect();
        let want = "f32 f(void)\n{\n  u32 r;\n  D_80250900 = D_80250900 * 0x41C64E6D + 0x3039;\n  r = (D_80250900 >> 0x10) & 0x7FFF;\n  return r / D_802553B4;\n}\n";
        assert!(texts.iter().any(|t| t == want), "{texts:?}");
    }

    #[test]
    fn leaves_a_call_between_alone() {
        let src = "void f(void)\n{\n  s32 t;\n  t = G + 1;\n  G = t;\n  g();\n  H = t;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_global_read_between_alone() {
        let src = "void f(void)\n{\n  s32 t;\n  t = G + 1;\n  H = G;\n  G = t;\n  K = t;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
