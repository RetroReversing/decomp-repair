//! assigned_bit_test_stage.py: stage a single-bit test `(x & BIT) != 0` assigned to a variable into a local.
//! Returns `None`/`"ni"` when Python raises `ValueError` in `int(..., 0)` (nonzero leading-zero decimals like `08`/`010`,
//! >4300 decimal digits, or >`u128` overflow).
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, digit_value, finditer, group, lstrip, re, Edit};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "assigned_bit_test_stage";
const LIMIT: usize = 10;
const PREFIX: &str = "bitTest";
const TYPE: &str = r"(?:[su](?:8|16|32)|int|char|short|unsigned(?:\s+(?:int|char|short))?|signed\s+char)";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

fn re_stmt() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let lvalue = format!(r"{IDENT}(?:(?:\.|->){IDENT}|\[[^][;=]*\])*");
        re(&format!(
            r"(?<=[;{{}}])(?P<gap>\s*)(?P<dest>{lvalue})\s*=(?!=)\s*(?P<value>[^;{{}}=!<>]*&[^;{{}}]*);"
        ))
    })
}

fn re_test1() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(&format!(r"\((?P<word>.+?)\s*&\s*(?P<bit>{NUMBER})\)\s*!=\s*0[uU]?\Z"))], DOTALL))
}

fn re_test2() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        rx(
            &[&cs(&format!(
                r"\(\s*u32\s*\)\s*\((?P<word>.+?)\s*&\s*(?P<bit>{NUMBER})\)\s*>\s*0[uU]?\Z"
            ))],
            DOTALL,
        )
    })
}

fn re_cast() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(&format!(r"\(\s*{TYPE}\s*\)\s*\((?P<inner>.*)\)\Z"))], DOTALL))
}

fn re_side_effect() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\((?!\s*\*)")))
}

fn balanced(text: &[char]) -> bool {
    let mut depth: i64 = 0;
    for &c in text {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

fn int0_bit(raw: &[char]) -> Result<u128, ()> {
    let mut s = raw;
    while !s.is_empty() && (s[s.len() - 1] == 'u' || s[s.len() - 1] == 'U') {
        s = &s[..s.len() - 1];
    }
    if s.is_empty() {
        return Err(());
    }
    if s.len() > 1 && s[0] == '0' && (s[1] == 'x' || s[1] == 'X') {
        let digits = &s[2..];
        if digits.is_empty() {
            return Err(());
        }
        let mut v: u128 = 0;
        for &c in digits {
            let d = c.to_digit(16).ok_or(())? as u128;
            v = v.checked_mul(16).ok_or(())?.checked_add(d).ok_or(())?;
        }
        return Ok(v);
    }
    if s.len() > 4300 {
        return Err(());
    }
    if s.len() > 1 && digit_value(s[0]) == Some(0) {
        for &c in s {
            if digit_value(c).ok_or(())? != 0 {
                return Err(());
            }
        }
        return Ok(0);
    }
    let mut v: u128 = 0;
    for &c in s {
        let d = digit_value(c).ok_or(())? as u128;
        v = v.checked_mul(10).ok_or(())?.checked_add(d).ok_or(())?;
    }
    Ok(v)
}

fn parse_test(value: &[char]) -> Result<Option<(Text, Text, Text)>, ()> {
    let mut val = strip(value);
    let mut cast = vec![];
    if let Some(wrapped) = re_cast().match_at(val, 0) {
        let inner = group(val, &wrapped, 1);
        let u32_prefix = cs("u32");
        let inner_ls = lstrip(inner);
        let starts_u32 = inner_ls.len() >= 3 && inner_ls[..3] == u32_prefix[..];
        if balanced(inner) && !starts_u32 {
            let rparen = val.iter().position(|&c| c == ')').unwrap();
            cast.extend_from_slice(&val[..=rparen]);
            cast.push(' ');
            val = strip(inner);
        }
    }
    for pattern in [re_test1(), re_test2()] {
        let Some(found) = pattern.match_at(val, 0) else { continue };
        let word = strip(group(val, &found, 1));
        let bit_raw = group(val, &found, 2);
        let bit = int0_bit(bit_raw)?;
        if bit < 2 || (bit & (bit - 1)) != 0 || !balanced(word) || re_side_effect().search(word, 0).is_some() {
            return Ok(None);
        }
        return Ok(Some((cast, word.to_vec(), bit_raw.to_vec())));
    }
    Ok(None)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() || contains(source, PREFIX) {
        return Some(vec![]);
    }
    let mut sites: Vec<(usize, usize, Text, (Text, Text, Text))> = vec![];
    for hit in finditer(re_stmt(), &part.clean, part.opening, part.end) {
        let val_slice = &source[hit[6].unwrap()..hit[7].unwrap()];
        if let Some(test) = parse_test(val_slice).ok()? {
            sites.push((
                hit[4].unwrap(),
                hit[1].unwrap(),
                source[hit[4].unwrap()..hit[5].unwrap()].to_vec(),
                test,
            ));
        }
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let build = |chosen: &[(usize, usize, Text, (Text, Text, Text))], shared: bool| -> Text {
        let mut names: Vec<String> = vec![];
        let mut edits: Vec<Edit> = vec![];
        for (number, (start, end, dest, (cast, word, bit))) in chosen.iter().enumerate() {
            let local = if shared {
                PREFIX.to_string()
            } else {
                format!("{PREFIX}{number}")
            };
            if !names.contains(&local) {
                names.push(local.clone());
            }
            let line = (rfind_char(source, '\n', *start) + 1) as usize;
            let prefix = &source[line..*start];
            let indent: String = if strip(prefix).is_empty() {
                prefix.iter().collect()
            } else {
                " ".to_string()
            };
            let separator = if indent == " " {
                " ".to_string()
            } else {
                format!("\n{indent}")
            };
            let word_s: String = word.iter().collect();
            let bit_s: String = bit.iter().collect();
            let dest_s: String = dest.iter().collect();
            let cast_s: String = cast.iter().collect();
            let (open_p, close_p) = if cast.is_empty() { ("", "") } else { ("(", ")") };
            let repl = format!(
                "{local} = {word_s} & {bit_s};{separator}{dest_s} = {cast_s}{open_p}{local} != 0{close_p};"
            );
            edits.push((*start, *end, cs(&repl)));
        }
        let declarations: String = names.iter().map(|l| format!("\n    int {l};")).collect();
        edits.push((part.opening + 1, part.opening + 1, cs(&declarations)));
        edit(source, &edits)
    };

    let mut out: Vec<Text> = vec![build(&sites, false)];
    if sites.len() > 1 {
        out.push(build(&sites, true));
        let take_n = LIMIT.saturating_sub(out.len());
        for site in sites.iter().take(take_n) {
            out.push(build(std::slice::from_ref(site), false));
        }
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let fam = cs(FAMILY);
    for text in out {
        if !seen.contains(&text) {
            seen.push(text.clone());
            dedup.push((fam.clone(), text));
        }
    }
    Some(dedup)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "assigned_bit_test_stage.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            Some(
                variants(&text(a[0]), &text(a[1]))
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
