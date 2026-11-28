//! hoisted_constant_loop_scope.py: a loop that ends on a literal, wrapped in a one-shot scope, with the counter's bump
//! scoped and the global read into a temporary. `variants(source, name, header)` answers every case itself.
use super::integer_repair_support::{edit, locals_for, refs, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "hoisted_constant_loop_scope";
const MARK: &str = "/*__repair_hoisted_constant*/";
const TEMPS: usize = 6;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(p)], 0, t) }

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn is_wide(t: &[char]) -> bool {
    matches!(super::csource::strip(t).iter().collect::<String>().as_str(), "s32" | "u32" | "int" | "unsigned int" | "signed int")
}

/// `_loops(clean, base, end)`: `(start of do, past the ;)` of each do-while comparing a name with a non-zero literal.
fn loops(clean: &[char], base: usize, end: usize) -> Vec<(usize, usize)> {
    let condition = format!(r"[ \t(]*(?:\([^()]*\)[ \t]*)?{IDENT}[ \t)]*(?:!=|==)[ \t]*([0-9a-fA-FxXuUlL]+)[ \t]*");
    let literal = r"(?:0[xX]0*[0-9a-fA-F]*[1-9a-fA-F][0-9a-fA-F]*|[1-9][0-9]*)[uUlL]*";
    let tail_re = re(r"\s*while\s*\(([^;]*)\)\s*;");
    let region = slice(clean, base, end);
    let mut found = vec![];
    for hit in re(r"\bdo\s*\{").find_all(region) {
        let opening = base + hit[1].unwrap() - 1;
        let stop = close(clean, opening, '{', '}').filter(|&s| s != 0);
        let tail = stop.and_then(|s| tail_re.match_at(slice(clean, s, end), 0));
        let (Some(stop), Some(tail)) = (stop, tail) else { continue };
        let tail_text = slice(clean, stop, end);
        let Some(c) = full(&condition, group(tail_text, &tail, 1)) else { continue };
        if full(literal, group(group(tail_text, &tail, 1), &c, 1)).is_some() {
            found.push((base + hit[0].unwrap(), stop + tail[1].unwrap()));
        }
    }
    found
}

fn scoped(statements: &[char]) -> Text {
    let words: Vec<String> = statements.iter().collect::<String>().split(|c: char| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_string()).collect();
    cs(&format!("{MARK}do {{ {} }} while (0);", words.join(" ")))
}

/// `_dead_temps(part)`.
fn dead_temps(part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let mut names = vec![];
    let assign = re(r"\s*=(?!=)");
    let boundary = re(r"(?:^|[;{}:])\s*$");
    let ret_before = re(r"\breturn\s*$");
    let semi = re(r"\s*;");
    for decl in locals_for(part) {
        if !is_wide(decl.type_(part)) { continue }
        let name = decl.name(part).to_vec();
        let ne = esc(&name);
        let mut clean_run = true;
        for (rs, rend) in refs(part, &decl) {
            let before = slice(clean, rs.saturating_sub(60), rs);
            let after = slice(clean, rend, rend + 12);
            if assign.match_at(after, 0).is_some() && boundary.search(before, 0).is_some() { continue }
            if ret_before.search(before, 0).is_some() && semi.match_at(after, 0).is_some() {
                let head = &clean[..rs];
                let cut = (0..head.len().saturating_sub(5)).rev().find(|&i| head[i..].starts_with(&cs("return"))).map_or(head.len(), |i| i);
                let earlier = rstrip(&head[..cut]);
                let pat = format!(r"(?:^|[;{{}}:])\s*{ne}\s*=(?!=)[^;{{}}]*;(?:\s*{IDENT}:)?$");
                if re(&pat).search(earlier, 0).is_some() { continue }
            }
            clean_run = false;
            break;
        }
        if clean_run { names.push(name); }
    }
    names
}

fn extern_integer(source: &[char], header: &[char], name: &[char]) -> bool {
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    re_m(&format!(r"^[ \t]*extern[ \t]+(?:s32|u32|int|unsigned int)[ \t]+{}[ \t]*;", esc(name))).search(&both, 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if source.windows(MARK.len()).any(|w| w == &cs(MARK)[..]) { return vec![] }
    let clean = &part.clean;
    let (base, end) = (part.opening + 1, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut wraps: Vec<(usize, Vec<Edit>)> = vec![];
    for depth in [1usize, 2] {
        let edits: Vec<Edit> = loops(clean, base, end).into_iter().map(|(start, stop)| {
            let mut t = cs(MARK);
            for _ in 0..depth { t.extend(cs("do { ")); }
            t.extend_from_slice(slice(source, start, stop));
            for _ in 0..depth { t.extend(cs(" } while (0);")); }
            (start, stop, t)
        }).collect();
        if !edits.is_empty() {
            out.push((cs(FAMILY), edit(source, &edits)));
            wraps.push((depth, edits));
        }
    }
    let wrap1: Option<&Vec<Edit>> = wraps.iter().find(|w| w.0 == 1).map(|w| &w.1);
    let if_re = re(&format!(
        r"\bif[ \t]*\([ \t]*({IDENT})[ \t]*(?:>=|<=|<|>|!=|==)(?:[ \t(]*\((?:u32|s32|int|unsigned int)\)[ \t]*|[ \t(]*)({IDENT})[ \t]*\)"
    ));
    let run_re = re(&format!(r"((?:\s*{IDENT}[ \t]*\+=[ \t]*{NUMBER}[ \t]*;){{1,3}})\s*$"));
    let mut bumps = vec![];
    for hit in finditer(&if_re, clean, base, end) {
        let hs = span(&hit, 0).0;
        let shift = base.max(hs.saturating_sub(200));
        let window = slice(clean, shift, hs);
        let Some(run) = run_re.search(window, 0) else { continue };
        if !extern_integer(source, header, group(clean, &hit, 2)) { continue }
        let (rs, re_) = span(&run, 1);
        let (start, stop) = (shift + rs, shift + re_);
        let var = esc(group(clean, &hit, 1));
        if re(&format!(r"(?<![\w.>*]){var}[ \t]*\+=")).search(slice(clean, start, stop), 0).is_none() { continue }
        let run_text = group(window, &run, 1);
        bumps.push((hit.clone(), start + run_text.len() - lstrip(run_text).len(), stop));
    }
    if bumps.is_empty() { return out }
    let temps: Vec<Text> = dead_temps(&part).into_iter().take(TEMPS).collect();
    for (hit, start, stop) in &bumps {
        let line = source[..*start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead = &source[line..*start];
        let indent: Text = lead.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let scope = scoped(slice(source, *start, *stop));
        out.push((cs(FAMILY), edit(source, &[(*start, *stop, scope.clone())])));
        if let Some(w) = wrap1 {
            let mut e = w.clone();
            e.push((*start, *stop, scope.clone()));
            out.push((cs(FAMILY), edit(source, &e)));
        }
        let (gs, ge) = span(hit, 2);
        let global = group(clean, hit, 2);
        for temp in &temps {
            let mut text = temp.clone();
            text.extend(cs(" = "));
            text.extend_from_slice(global);
            text.extend(cs(";\n"));
            text.extend_from_slice(&indent);
            text.extend_from_slice(&scope);
            let load: Vec<Edit> = vec![(*start, *stop, text), (gs, ge, temp.clone())];
            out.push((cs(FAMILY), edit(source, &load)));
            if let Some(w) = wrap1 {
                let mut e = w.clone();
                e.extend(load.iter().cloned());
                out.push((cs(FAMILY), edit(source, &e)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoisted_constant_loop_scope.variants" => {
            let header = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
