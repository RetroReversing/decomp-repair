//! fence_unwrap_slide.py: a one-statement `do { } while (0)` fence opened, and the statement it held slid past its neighbours.
//! A fence `local_read_fence` wrote (`{ T *__fence_p; do { __fence_p = p; } while (0); __fence_p->n -= k; }`) is opened to its plain
//! statement and slid the same way: one N64 allocator's saved best had it round a size update that a sibling SN GCC 2.7.2 build
//! wants plain and one statement later (225 there; opened alone 435, both 0).
//! `None` (keep the Python): when `statement_slide.variants` itself hands back (its `Err`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::{local_read_fence, statement_slide, store_run_order};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "fence_unwrap_slide";
const LIMIT: usize = 8;

const FENCE: &str = r"^(?P<indent>[ \t]*)do[ \t]*\{[ \t]*(?P<body>[^{};\n]*;)[ \t]*\}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;[ \t]*$";
const SIMPLE: &str = r"\s*[A-Za-z_]\w*(?:\s*(?:\[[^\[\]]*\]|->\s*\w+|\.\s*\w+))*\s*(?:[-+*/&|^]|<<|>>)?=\s*[^;(){}]*;\s*$";

/// The source's lines, stripped, without the first that is `line`.
fn without(text: &[char], line: &[char]) -> Vec<Text> {
    let mut lines: Vec<Text> = text.split(|&c| c == '\n').map(|l| super::csource::strip(l).to_vec()).collect();
    if let Some(k) = lines.iter().position(|l| l == line) { lines.remove(k); }
    lines
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let (fence_re, simple_re) = (re_m(FENCE), re(SIMPLE));
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let mut fences: Vec<(usize, usize, Text)> = vec![];
    for fence in finditer(&fence_re, &clean, opening, end) {
        let body = slice(source, fence[4].unwrap(), fence[5].unwrap());
        if simple_re.match_at(body, 0).is_none() || body.windows(2).any(|w| w == ['=', '=']) { continue; }
        let fs = fence[0].unwrap();
        let indent = slice_from(source, fs).iter().take_while(|&&c| c == ' ' || c == '\t').count();
        fences.push((fs + indent, fence[1].unwrap(), super::csource::strip(body).to_vec()));
    }
    let own = fences.len();
    fences.extend(local_read_fence::scoped_copies(&clean, source, opening + 1, end).into_iter()
        .filter(|(_, _, body)| simple_re.match_at(body, 0).is_some() && !body.windows(2).any(|w| w == ['=', '='])));
    let mut limit = LIMIT;
    for (k, (from, to, line)) in fences.into_iter().enumerate() {
        if k == own { limit = out.len() + LIMIT; } // (the scratch copies have an allowance of their own)
        if out.len() >= limit { continue; }
        let mut opened: Text = slice(source, 0, from).to_vec();
        opened.extend_from_slice(&line);
        opened.extend_from_slice(slice_from(source, to));
        let index = opened[..from].iter().filter(|&&c| c == '\n').count();
        let mut moved = statement_slide::variants(&opened, name, header).ok()?;
        // statement_slide reads no typed member (`p->size`); store_run_order does, and its children where this line alone moved are slides
        let rest = without(&opened, &line);
        moved.extend(store_run_order::variants(&opened, name, header).unwrap_or_default().into_iter().filter(|(_, x)| without(x, &line) == rest));
        for (_, text) in moved {
            let at_line = text.split(|&c| c == '\n').nth(index).map(|l| super::csource::strip(l) == &line[..]).unwrap_or(false);
            if text == opened || seen.contains(&text) || at_line { continue; }
            seen.push(text.clone());
            out.push((FAMILY.to_string(), text));
            if out.len() >= limit { break; }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "fence_unwrap_slide.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            Some(variants(&source, &fname, &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct Blk { struct Blk *next; s32 pad; s32 start; s32 end; u32 size; } Blk;\n\
void take(Blk *p, Blk *n, s32 at, u32 k) {\n    n->size = k;\n    p->start += k;\n";

    fn children(middle: &str) -> Vec<String> {
        let source = cs(&format!("{HEAD}{middle}    p->end += k;\n    done();\n}}\n"));
        variants(&source, &cs("take"), &[]).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_scratch_copy_fence_is_opened_and_its_statement_slid_in_one_child() {
        let want = format!("{HEAD}    p->end += k;\n    p->size -= k;\n    done();\n}}\n");
        for middle in ["    { Blk *__fence_p; do { __fence_p = p; } while (0); __fence_p->size -= k; }\n",
                       "    do { p->size -= k; } while (0);\n"] {
            let found = children(middle);
            assert!(found.contains(&want), "{found:#?}");
            assert!(found.iter().all(|t| !t.contains("__fence_") && !t.contains("while (0)")), "{found:#?}");
        }
    }

    #[test]
    fn a_copy_of_another_pointer_is_left_alone() {
        assert!(children("    { Blk *__fence_p; do { __fence_p = n; } while (0); __fence_p->size -= k; }\n").is_empty());
    }
}
