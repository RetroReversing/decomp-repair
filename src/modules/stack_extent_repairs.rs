//! stack_extent_repairs.py: a stack object m2c declared as one scalar, sized as the target's frame lays it out.
//! `variants` answers `None` (keep the Python) when the assembly holds a stack offset Python's `int(text, 0)` rejects
//! (a decimal with a leading zero), one with a non-ASCII digit, or a number beyond 30 digits.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::cs;

const FAMILY: &str = "stack_object_extent";
type S = Vec<char>;

pub fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" => 2,
        "s32" | "u32" | "f32" | "M2C_UNK" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

/// `int(text, 0)` for `-?(0x[0-9a-fA-F]+|\d+)`; `Err` when Python raises or the value is out of this port's domain.
pub fn int0(t: &[char]) -> Result<i128, ()> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    if t.len() > 30 || t.iter().any(|c| !c.is_ascii()) {
        return Err(());
    }
    let s: String = t.iter().collect();
    let v = if let Some(h) = s.strip_prefix("0x") {
        i128::from_str_radix(h, 16).map_err(|_| ())?
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
            return Err(());
        }
        s.parse::<i128>().map_err(|_| ())?
    };
    Ok(if neg { -v } else { v })
}

fn ends_with_amp(t: &[char]) -> bool {
    re(r"(?&)\s*$").search(t, 0).is_some()
}

/// `stack_marks(asm)`: offsets the target stores to or takes the address of; `None` when `int(text, 0)` would raise or is out of domain.
pub fn stack_marks(asm: &[char]) -> Option<Vec<i128>> {
    let mut marks: Vec<i128> = vec![];
    for p in [r"\b(?:sw|sd|sdc1|swc1|sh|sb)\s+\$\w+\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\(\$sp\)", r"\baddiu\s+\$\w+\s*,\s*\$sp\s*,\s*(0x[0-9a-fA-F]+|\d+)"] {
        for m in finditer(&re(p), asm, 0, usize::MAX) {
            let v = int0(&asm[m[2].unwrap()..m[3].unwrap()]).ok()?;
            if !marks.contains(&v) {
                marks.push(v);
            }
        }
    }
    marks.sort();
    Some(marks)
}

/// `text` without the `spNN` declarations strictly inside `(offset, later)` that are named nowhere else.
fn without_unused_inside(text: &[char], offset: i128, later: i128) -> Option<S> {
    let clean = blank(text);
    let decl = re_m(r"^[ \t]*[A-Za-z_]\w*[\s*]+(sp([0-9A-Fa-f]+))\s*(?:\[[^\]\n]*\])?[ \t]*;[ \t]*\n");
    let mut cut = vec![];
    for hit in finditer(&decl, &clean, 0, clean.len()) {
        let var: String = clean[hit[2]?..hit[3]?].iter().collect();
        let digits: String = clean[hit[4]?..hit[5]?].iter().collect();
        let at = i128::from_str_radix(&digits, 16).ok()?;
        if at > offset && at < later && finditer(&re(&format!(r"\b{var}\b")), &clean, 0, clean.len()).len() == 1 {
            cut.push((hit[0]?, hit[1]?));
        }
    }
    if cut.is_empty() {
        return None;
    }
    let mut out = text.to_vec();
    for (a, b) in cut.into_iter().rev() {
        out.drain(a..b);
    }
    Some(out)
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let marks = stack_marks(asm)?;
    let declaration = re_m(r"^([ \t]*)([A-Za-z_]\w*(?:\s*\*)?)\s+(sp([0-9A-Fa-f]+))\s*;[ \t]*\n");
    let unary = re(r"(?:[=(,?:{};)]|\breturn)\s*&\s*$");
    let follow = re(r"\s*(?:\.|\[|->|\()");
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&declaration, &clean, opening, end) {
        let g = |k: usize| clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let (var, off_text) = (g(3), g(4));
        if off_text.len() > 30 {
            return None;
        }
        let offset = i128::from_str_radix(&off_text.iter().collect::<String>(), 16).ok()?;
        let kind: String = crate::modules::csource::strip(&g(2)).iter().collect();
        let size = if kind.ends_with('*') { Some(4) } else { size_of(&kind) };
        let Some(size) = size else { continue };
        let hend = hit[1].unwrap();
        let var_s: String = var.iter().collect();
        let tail = &clean[hend..end];
        let uses = finditer(&re(&format!(r"\b{var_s}\b")), tail, 0, usize::MAX);
        let taken: Vec<bool> = uses.iter().map(|m| ends_with_amp(&clean[..hend + m[0].unwrap()])).collect();
        if uses.is_empty() || !taken.iter().any(|&x| x) {
            continue;
        }
        let values: Vec<&Vec<Option<usize>>> = if taken.iter().all(|&x| x) {
            vec![]
        } else {
            uses.iter().filter(|m| unary.search(&clean[..hend + m[0].unwrap()], 0).is_none()).collect()
        };
        let is_bytes = matches!(kind.as_str(), "s8" | "u8" | "char");
        if !values.is_empty()
            && (!is_bytes
                || values.iter().any(|m| {
                    follow.match_at(&clean[hend + m[1].unwrap()..], 0).is_some() || ends_with_amp(&clean[..hend + m[0].unwrap()])
                }))
        {
            continue;
        }
        let Some(&later) = marks.iter().find(|&&m| m > offset) else { continue };
        let extent = later - offset;
        if extent <= size || extent > 0x400 {
            continue;
        }
        let mut body: S = source[hend..end].to_vec();
        let typed = format!("{kind} {var_s}[{}];", std::cmp::max(1, extent / size));
        let shapes: Vec<Option<String>> = if !values.is_empty() {
            for m in values.iter().rev() {
                let at = m[1].unwrap();
                body.splice(at..at, cs("[0]"));
            }
            vec![Some(typed)]
        } else {
            vec![Some(format!("char {var_s}[0x{extent:X}];")), if size > 1 { Some(typed) } else { None }]
        };
        body = sub(&re(&format!(r"(?&)\s*\b{var_s}\b")), &body, &var);
        for written in shapes.into_iter().flatten() {
            let mut text: S = source[..hit[0].unwrap()].to_vec();
            text.extend(g(1));
            text.extend(cs(&written));
            text.push('\n');
            text.extend(&body);
            text.extend_from_slice(&source[end..]);
            // An `spNN` inside the object's extent that nothing names is m2c's padding, part of the object itself:
            // sizing the object and keeping it, or dropping it alone, each scored 6 where both together are 0.
            if let Some(without) = without_unused_inside(&text, offset, later) {
                if !result.iter().any(|(_, t)| *t == without) {
                    result.push((cs(FAMILY), without));
                }
            }
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_extent_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unused_pad_inside_the_sized_object_goes_with_it() {
        let source = cs("void f(void) {\n    s32 sp50;\n    u8 sp60[0x20];\n    g(&sp50);\n}\n");
        let asm = cs("addiu $s0, $sp, 0x50\nsw $ra, 0x80($sp)\n");
        let out = variants(&source, &cs("f"), &asm).unwrap();
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("sp50[0x30];") && !first.contains("sp60"), "{first}");
    }
}
