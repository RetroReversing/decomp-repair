//! inline_param_width.py: a `static inline` helper's integer parameter (or return type) declared at another width.
//! `variants(source, name, header='')` is the only public function (the header is unused, as in Python). `None`: an integer
//! literal the Python's `int(text, 0)` rejects (a decimal with a leading zero) or one over 128 bits: keep the Python.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "inline_param_width";
const LIMIT: usize = 24;
const WIDTHS: [&str; 5] = ["u16", "u8", "s16", "u32", "s32"];

fn bits_of(width: &str) -> usize {
    match width {
        "u8" => 8,
        "u16" => 16,
        "s16" => 15,
        _ => 32,
    }
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `_python_close(text, at)`: the index where the parentheses opened at or after `at` balance, or `None`.
fn close_at(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate().skip(at) {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `_arguments(text)`: the top-level comma-separated pieces, stripped.
fn arguments(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if c == ',' && depth == 0 {
            parts.push(strip(&text[start..at]).to_vec());
            start = at + 1;
        }
    }
    parts.push(strip(&text[start..]).to_vec());
    parts
}

/// `int(text, 0).bit_length()` for text matching `0[xX][0-9a-fA-F]+|\d+`; `None` where Python raises or the value is huge.
fn bit_length(text: &[char]) -> Option<usize> {
    if text.len() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        let digits: Vec<u32> = text[2..].iter().map(|c| c.to_digit(16)).collect::<Option<_>>()?;
        let rest: Vec<u32> = digits.iter().copied().skip_while(|&d| d == 0).collect();
        return Some(match rest.first() {
            None => 0,
            Some(&d) => 4 * (rest.len() - 1) + (32 - d.leading_zeros() as usize),
        });
    }
    if !text.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let value: u128 = if text.iter().all(|&c| c == '0') {
        0
    } else if text[0] == '0' {
        return None; // `int("08", 0)` raises
    } else {
        text.iter().collect::<String>().parse().ok()?
    };
    Some(128 - value.leading_zeros() as usize)
}

/// `_bits(arg)`: how many value bits `arg` can carry at most, 32 when it is not evident.
fn bits(arg: &[char]) -> Option<usize> {
    let mut arg = strip(arg).to_vec();
    while arg.first() == Some(&'(') && close_at(&arg, 0) == Some(arg.len() - 1) {
        arg = strip(&arg[1..arg.len() - 1]).to_vec();
    }
    if re(r"(?:0[xX][0-9a-fA-F]+|\d+)\Z").match_at(&arg, 0).is_some() {
        return Some(bit_length(&arg)?.max(1));
    }
    let mask = re(r"(?<!&)&\s*(0[xX][0-9a-fA-F]+|\d+)\s*$").search(&arg, 0);
    let (mut depth, mut loose) = (0i64, false);
    for (at, &c) in arg.iter().enumerate() {
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if depth == 0 {
            let is_loose = if "^?,".contains(c) {
                true
            } else if c == '|' {
                // `'|' not in arg[at-1:at+2].replace('|', '', 1)`; at 0 the start counts from the end
                let n = arg.len();
                let a = if at == 0 { n - 1 } else { at - 1 };
                let window = slice(&arg, a, at + 2);
                let mut w = window.to_vec();
                if let Some(p) = w.iter().position(|&x| x == '|') {
                    w.remove(p);
                }
                !w.contains(&'|')
            } else {
                false
            };
            if is_loose {
                loose = true;
            }
        }
    }
    if let (Some(m), false) = (&mask, loose) {
        return bit_length(group(&arg, m, 1));
    }
    if let Some(cast) = re(r"\(\s*(u8|u16)\s*\)").match_at(&arg, 0) {
        return Some(bits_of(&group(&arg, &cast, 1).iter().collect::<String>()));
    }
    if re(r"(?:\*\s*\(\s*\(\s*(?:u8|u16)\s*\*\s*\)[^;]*\))\Z").match_at(&arg, 0).is_some() {
        let second: Text = arg.split(|&c| c == '*').nth(1).unwrap_or(&[]).to_vec();
        return Some(if second.windows(2).any(|w| w == ['u', '8']) { 8 } else { 16 });
    }
    Some(32)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let head_re = re_m(&format!(
        r"^[ \t]*(?:static\s+inline|inline\s+static)\s+([^;{{()]*?)\b({IDENT})\s*\(([^)]*)\)\s*\{{"
    ));
    let piece_re = re(&format!(r"(\s*)(u8|u16|s16|u32|s32|int|unsigned int)(\s+)({IDENT})(\s*)\Z"));
    let ret_re = re(r"\s*(u8|u16|s16|u32|s32|int)\s*\Z");
    let mut out: Vec<(Text, Text)> = vec![];
    for head in finditer(&head_re, source, 0, source.len()) {
        let fname = group(source, &head, 2);
        if fname == name {
            continue;
        }
        let params = group(source, &head, 3);
        let params_start = head[6].unwrap();
        let head_end = head[1].unwrap();
        let mut offset = 0usize;
        for piece in params.split(|&c| c == ',') {
            if let Some(found) = piece_re.match_at(piece, 0) {
                let (s2, e2) = (found[4].unwrap(), found[5].unwrap());
                let (start, end) = (params_start + offset + s2, params_start + offset + e2);
                let index = if offset > 0 { params[..offset].split(|&c| c == ',').count() - 1 } else { 0 };
                let mut need = 0usize;
                let call_re = re(&format!(r"\b{}\s*\(", fname.iter().collect::<String>()));
                let rest = slice_from(source, head_end);
                for call in call_re.find_all(rest) {
                    let at = head_end + call[1].unwrap() - 1;
                    let shut = close_at(source, at).filter(|&s| s != 0);
                    let args = match shut {
                        Some(s) => arguments(slice(source, at + 1, s)),
                        None => vec![],
                    };
                    let b = if index < args.len() { bits(&args[index])? } else { 32 };
                    need = need.max(b);
                }
                let current: String = group(piece, &found, 2).iter().collect();
                for width in WIDTHS {
                    if width != current && bits_of(width) >= need {
                        let mut t = source[..start].to_vec();
                        t.extend(cs(width));
                        t.extend_from_slice(&source[end..]);
                        out.push((cs(FAMILY), t));
                    }
                }
            }
            offset += piece.len() + 1;
        }
        let ret_text = group(source, &head, 1);
        if let Some(ret) = ret_re.match_at(ret_text, 0) {
            let replaced: Text = source.iter().map(|&c| if c == '{' { '(' } else if c == '}' { ')' } else { c }).collect();
            let shut = close_at(&replaced, head_end - 1).filter(|&s| s != 0);
            let body: &[char] = match shut {
                Some(s) => slice(source, head_end, s),
                None => &[],
            };
            let mut values: Vec<Text> = vec![];
            for m in re(r"\breturn\b\s*([^;]*);").find_all(body) {
                values.push(group(body, &m, 1).to_vec());
            }
            let mut need = 32usize;
            if !values.is_empty() {
                need = 0;
                for v in &values {
                    need = need.max(bits(v)?);
                }
            }
            let (start, end) = (head[2].unwrap() + ret[2].unwrap(), head[2].unwrap() + ret[3].unwrap());
            let current: String = group(ret_text, &ret, 1).iter().collect();
            for width in WIDTHS {
                if width != current && bits_of(width) >= need {
                    let mut t = source[..start].to_vec();
                    t.extend(cs(width));
                    t.extend_from_slice(&source[end..]);
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "inline_param_width.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
