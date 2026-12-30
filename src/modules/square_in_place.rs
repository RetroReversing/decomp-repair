//! square_in_place.py: a difference squared for the last time, written as the local multiplied in place.
//! Complete for every argument.
use super::csource::sub_with;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "square_in_place";
const LIMIT: usize = 8;

fn in_loop(clean: &[char], lo: usize, position: usize) -> bool {
    let mut opened: Vec<usize> = vec![];
    for i in lo..position {
        if clean[i] == '{' {
            opened.push(i);
        } else if clean[i] == '}' && !opened.is_empty() {
            opened.pop();
        }
    }
    let tail = re(r"\b(?:do|(?:for|while)\s*\([^{}]*\))\s*$");
    opened.iter().any(|&at| tail.search(slice(clean, at.saturating_sub(200).max(lo), at), 0).is_some())
}

fn jumps_back(clean: &[char], lo: usize, hi: usize, position: usize) -> bool {
    let gotos = re(r"\bgoto\s+(\w+)");
    let after = slice(clean, position, hi);
    gotos.find_all(after).iter().any(|m| {
        let label: String = grp(after, m, 1).unwrap().iter().collect();
        re_m(&format!(r"^[ \t]*{label}[ \t]*:")).search(slice(clean, lo, position), 0).is_some()
    })
}

fn shifted(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(Text, Text)> {
    let shifted_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*(\([ \t]*u32[ \t]*\)[ \t]*)?\([ \t]*\2[ \t]*\*[ \t]*\2[ \t]*\)[ \t]*>>[ \t]*(0[xX][0-9a-fA-F]+|[0-9]+)[ \t]*;[ \t]*$");
    let region = slice(clean, lo, hi);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for found in finditer(&shifted_re, clean, lo, hi) {
        let indent: String = grp(clean, &found, 1).unwrap().iter().collect();
        let var: String = grp(clean, &found, 2).unwrap().iter().collect();
        let cast = grp(clean, &found, 3);
        let shift: String = grp(clean, &found, 4).unwrap().iter().collect();
        let Some(decl) = re_m(&format!(r"^[ \t]*(s32|u32|int|long)\s+{var}\s*;")).search(region, 0) else { continue };
        let dtype: String = grp(region, &decl, 1).unwrap().iter().collect();
        let tail = if dtype == "u32" || cast.is_none() {
            format!("{var} >>= {shift};")
        } else {
            format!("{var} = (u32) {var} >> {shift};")
        };
        edits.push((found[0].unwrap(), found[1].unwrap(), cs(&format!("{indent}{var} *= {var};\n{indent}{tail}"))));
    }
    let mut groups: Vec<Vec<(usize, usize, Text)>> = vec![];
    if edits.len() > 1 {
        groups.push(edits.clone());
    }
    groups.extend(edits.into_iter().map(|one| vec![one]));
    groups.into_iter().take(LIMIT).map(|g| (cs(FAMILY), edit(source, &g))).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo) = (&part.clean, part.opening + 1);
    let hi = part.end - 1;
    if re(r"\bvolatile\b").search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let square = re(r"\(\s*([A-Za-z_]\w*)\s*\*\s*\1\s*\)");
    let line_re = re_m(r"^([ \t]*)((?:if[ \t]*\()?[^{}\n]*(?:;|\{))[ \t]*$");
    let mut out = shifted(source, clean, lo, hi);
    for line in finditer(&line_re, clean, lo, hi) {
        let (ls, le) = (line[0].unwrap(), line[1].unwrap());
        let (ts, te) = (line[4].unwrap(), line[5].unwrap());
        let text = &clean[ts..te];
        let ts_str: String = text.iter().collect();
        // asked first: the two that follow scan the function, and most lines square nothing
        let squares = square.find_all(text);
        if squares.is_empty() || ts_str.starts_with("else") || ts_str.starts_with("for") || ts_str.starts_with("while")
            || in_loop(clean, lo, ls)
            || jumps_back(clean, lo, hi, ls)
        {
            continue;
        }
        let mut order: Vec<Text> = vec![];
        let mut sites: Vec<Vec<(usize, usize)>> = vec![];
        for f in squares {
            let var = grp(text, &f, 1).unwrap().to_vec();
            let k = match order.iter().position(|v| *v == var) {
                Some(k) => k,
                None => {
                    order.push(var);
                    sites.push(vec![]);
                    order.len() - 1
                }
            };
            sites[k].push((f[0].unwrap(), f[1].unwrap()));
        }
        let mut chosen: Vec<usize> = vec![];
        for (k, var) in order.iter().enumerate() {
            let v: String = var.iter().collect();
            if re_m(&format!(r"^[ \t]*(?:s32|u32|int|long)\s+{v}\s*;")).search(slice(clean, lo, hi), 0).is_none() {
                continue;
            }
            let rest = sub_with(&square, text, |t, m| {
                if group(t, m, 1) == var.as_slice() { vec![] } else { t[m[0].unwrap()..m[1].unwrap()].to_vec() }
            });
            let word = re(&format!(r"\b{v}\b"));
            if word.search(&rest, 0).is_some() || word.search(slice(clean, le, hi), 0).is_some() {
                continue;
            }
            chosen.push(k);
        }
        let mut groups: Vec<Vec<usize>> = vec![];
        if chosen.len() > 1 {
            groups.push(chosen.clone());
        }
        groups.extend(chosen.iter().map(|&k| vec![k]));
        for group in groups {
            let indent: String = clean[line[2].unwrap()..line[3].unwrap()].iter().collect();
            let mut ins = String::new();
            for &k in &group {
                let v: String = order[k].iter().collect();
                ins.push_str(&format!("{indent}{v} *= {v};\n"));
            }
            let mut edits = vec![(ls, ls, cs(&ins))];
            for &k in &group {
                for &(a, b) in &sites[k] {
                    edits.push((ts + a, ts + b, order[k].clone()));
                }
            }
            out.push((cs(FAMILY), edit(source, &edits)));
            if out.len() >= LIMIT {
                out.truncate(LIMIT);
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "square_in_place.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
