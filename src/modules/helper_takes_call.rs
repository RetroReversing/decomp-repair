//! The call every caller of a `static` helper makes for its argument, made in the helper.
//!
//! ```text
//! static inline u8 *find(u8 *p) { .. }                     static inline u8 *find(void *of_) { u8 *p = frame(TABLE, of_); .. }
//! h = find(frame(TABLE, a->spr))[4];                   ->  h = find(a->spr)[4];
//! h += find(frame(TABLE, b->spr))[4];                      h += find(b->spr)[4];
//! ```
//!
//! A helper written out in place gives each parameter a copy of its argument first. With the call outside, its result is copied
//! into the helper's own pointer, one register more for every use; inside, the result is that pointer. The new parameter
//! has the type the called function's prototype gives it.
//!
//! No JSON rule: it takes the helper's signature and body and every call of it, in one child, and only when all the calls agree in
//! the function they call and in every argument but one. A rule edits the signature of the function itself only, and can't ask
//! that nothing else calls the helper another way.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "helper_takes_call";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "helper_takes_call",
    families: &["helper_takes_call"],
    needs: &["source", "name", "header"],
    order: 184,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

fn trim(clean: &[char], (mut s, mut e): (usize, usize)) -> (usize, usize) {
    while s < e && py_isspace(clean[s]) {
        s += 1;
    }
    while s < e && py_isspace(clean[e - 1]) {
        e -= 1;
    }
    (s, e)
}

/// The spans between the commas of the brackets opening at `open`, and the place past the closing one.
fn arguments(clean: &[char], open: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let end = close_paren(clean, open)?;
    let (mut depth, mut from, mut out) = (0i32, open + 1, vec![]);
    for k in open + 1..end - 1 {
        match clean[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(trim(clean, (from, k)));
                from = k + 1;
            }
            _ => {}
        }
    }
    let last = trim(clean, (from, end - 1));
    if last.0 < last.1 || !out.is_empty() {
        out.push(last);
    }
    Some((out, end))
}

fn squeeze(t: &[char]) -> String {
    t.iter().filter(|c| !py_isspace(**c)).collect()
}

/// The type of parameter `n` in the prototype of `callee`, its name taken out.
fn parameter_type(text: &[char], callee: &[char], n: usize) -> Option<String> {
    let word: String = escape(callee).iter().collect();
    let m = re(&format!(r"(?m)^[ \t]*(?:extern\s+)?(?:const\s+)?{IDENT}[\s*]+{word}\s*\(")).search(text, 0)?;
    let open = m[1].unwrap() - 1;
    let (list, end) = arguments(text, open)?;
    if text[end..].iter().find(|c| !py_isspace(**c)) != Some(&';') {
        return None;
    }
    let (s, e) = *list.get(n)?;
    let part: String = text[s..e].iter().collect();
    let m = re(r"\A((?:const\s+)?(?:struct\s+)?\w+(?:\s*\*+|))\s*(\w*)\Z").match_at(&cs(&part), 0)?;
    let base: String = cs(&part)[m[2].unwrap()..m[3].unwrap()].iter().collect();
    (base != "void" && !base.is_empty()).then_some(base)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&re(&format!(r"\bstatic\s+(?:__?)?(?:inline(?:__)?\s+)?[\w\s*]*?\b({IDENT})\s*\(")), clean, 0, part.opening) {
        let helper = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
        let open = m[1].unwrap() - 1;
        let Some((params, end)) = arguments(clean, open) else { continue };
        let Some(body) = (end..clean.len()).find(|&k| !py_isspace(clean[k])).filter(|&k| clean[k] == '{') else { continue };
        let word: String = escape(&helper).iter().collect();
        // every other mention has to be a call
        let places: Vec<usize> = finditer(&re(&format!(r"\b{word}\b")), clean, 0, clean.len()).iter().map(|c| c[0].unwrap()).filter(|&c| c != m[2].unwrap()).collect();
        let calls: Option<Vec<Vec<(usize, usize)>>> = places
            .iter()
            .map(|&c| {
                let at = (c + helper.len()..clean.len()).find(|&k| !py_isspace(clean[k])).filter(|&k| clean[k] == '(')?;
                arguments(clean, at).map(|a| a.0).filter(|a| a.len() == params.len())
            })
            .collect();
        let Some(calls) = calls.filter(|c| !c.is_empty()) else { continue };
        for (n, &(ps, pe)) in params.iter().enumerate() {
            let Some(p) = re(r"\A([\w\s]+?\*+|\w+(?:\s+\w+)?)\s*\b(\w+)\Z").match_at(&clean[ps..pe], 0) else { continue };
            let kind: String = clean[ps + p[2].unwrap()..ps + p[3].unwrap()].iter().collect();
            let own: String = clean[ps + p[4].unwrap()..ps + p[5].unwrap()].iter().collect();
            // the call each caller makes for this argument: its function and its own arguments
            let inner: Option<Vec<(Text, Vec<(usize, usize)>)>> = calls
                .iter()
                .map(|args| {
                    let (s, e) = args[n];
                    let f = re(&format!(r"({IDENT})\s*\(")).match_at(clean, s)?;
                    let (list, end) = arguments(clean, f[1].unwrap() - 1)?;
                    (end == e && !list.is_empty()).then(|| (clean[f[2].unwrap()..f[3].unwrap()].to_vec(), list))
                })
                .collect();
            let Some(inner) = inner else { continue };
            let (callee, first) = (&inner[0].0, &inner[0].1);
            if *callee == helper || inner.iter().any(|i| i.0 != *callee || i.1.len() != first.len()) {
                continue;
            }
            let differ: Vec<usize> = (0..first.len()).filter(|&k| inner.iter().any(|i| squeeze(&source[i.1[k].0..i.1[k].1]) != squeeze(&source[first[k].0..first[k].1]))).collect();
            // one call only: its last argument is what differs, the ones before being the table or the owner
            let k = match differ[..] {
                [k] => k,
                [] if inner.len() == 1 => first.len() - 1,
                _ => continue,
            };
            // the others are named by the helper now: nothing a caller's local could be
            let fixed = |a: &(usize, usize)| re(r"\A(?:&\s*[A-Z]\w*|[A-Z]\w*|(?:\([\w\s]+\**\s*\)\s*)?(?:0[xX][0-9a-fA-F]+|\d+))\Z").match_at(&clean[a.0..a.1], 0).is_some();
            if (0..first.len()).any(|q| q != k && !fixed(&first[q])) {
                continue;
            }
            let Some(taken) = parameter_type(clean, callee, k).or_else(|| parameter_type(header, callee, k)) else { continue };
            let gap = |t: &str| if t.ends_with('*') { "" } else { " " };
            let list: Vec<String> = (0..first.len()).map(|q| if q == k { "of_".to_string() } else { source[first[q].0..first[q].1].iter().collect() }).collect();
            let mut edits: Vec<Edit> = vec![
                (ps, pe, cs(&format!("{taken}{}of_", gap(&taken)))),
                (body + 1, body + 1, cs(&format!("\n    {kind}{}{own} = {}({});", gap(&kind), callee.iter().collect::<String>(), list.join(", ")))),
            ];
            for (args, i) in calls.iter().zip(&inner) {
                edits.push((args[n].0, args[n].1, source[i.1[k].0..i.1[k].1].to_vec()));
            }
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "helper_takes_call.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "u8 *frame(void *table, void *sprite);\nstatic inline u8 *find(u8 *p)\n{\n    return p + 1;\n}\n";

    fn all(body: &str) -> Vec<String> {
        variants(&cs(&format!("{HEAD}s32 f(A *a, A *b) {{\n{body}\n}}\n")), &cs("f"), &[]).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_call_every_caller_makes_goes_into_the_helper() {
        let out = all("    return find(frame((void *)0x03001000, a->spr))[4] + find(frame((void *)0x03001000, b->spr))[4];");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("static inline u8 *find(void *of_)\n{\n    u8 *p = frame((void *)0x03001000, of_);\n    return p + 1;"), "{}", out[0]);
        assert!(out[0].contains("return find(a->spr)[4] + find(b->spr)[4];"), "{}", out[0]);
    }

    #[test]
    fn callers_that_differ_keep_theirs() {
        assert!(all("    return find(frame((void *)0x03001000, a->spr))[4] + find(a->raw)[4];").is_empty());
        assert!(all("    return find(frame(a, a->spr))[4] + find(frame(b, b->spr))[4];").is_empty());
        // a caller's local can't be named in the helper
        assert!(all("    return find(frame(a, a->spr))[4] + find(frame(a, b->spr))[4];").is_empty());
    }
}
