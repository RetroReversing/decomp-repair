//! loop_scaled_index_local.py: a loop counter's one-off multiple (and a multiple the body reads several times) written as a
//! local set at the top of the loop body. Unsupported multiplier spellings
//! produce no candidates, so family discovery can continue.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, re, rstrip, slice, slice_from};
use super::wave3_m_util::{finditer, fullmatch, grp, int0};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "loop_scaled_index_local";
const SHARED: &str = "loop_scaled_index_shared";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `int(k, 0)` for a `NUMBER` match.
fn number(k: &[char]) -> R<u128> {
    if matches!(k.last(), Some('u' | 'U' | 'l' | 'L')) {
        return Err(());
    }
    int0(k)?.ok_or(())
}

/// `_loops(clean, start, end)`: `(counter, body_open, body_close)`.
fn loops(clean: &[char], start: usize, end: usize) -> Vec<(Text, usize, Option<usize>)> {
    let mut out = vec![];
    for hit in finditer(&re(r"\bfor\s*\("), clean, start, end) {
        let Some(shut) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        let pieces: Vec<&[char]> = slice(clean, hit[1].unwrap(), shut - 1).split(|&c| c == ';').collect();
        let Some(block) = re(r"\s*\{").match_at(slice_from(clean, shut), 0) else { continue };
        if pieces.len() != 3 {
            continue;
        }
        let Some(init) = re(&format!(r"\s*({IDENT})\s*=")).match_at(pieces[0], 0) else { continue };
        let c = grp(pieces[0], &init, 1).unwrap();
        let ce = e(c);
        if re(&format!(r"\b{ce}\s*(?:\+\+|\+=\s*1\b)|\+\+\s*{ce}\b")).search(pieces[2], 0).is_none() {
            continue;
        }
        let open_at = shut + block[1].unwrap() - 1;
        out.push((c.to_vec(), open_at, close(clean, open_at, '{', '}')));
    }
    for hit in finditer(&re(r"\bdo\s*\{"), clean, start, end) {
        let open_at = hit[1].unwrap() - 1;
        let Some(shut) = close(clean, open_at, '{', '}') else { continue };
        if re(r"\s*while\s*\(").match_at(slice_from(clean, shut), 0).is_none() {
            continue;
        }
        let region = slice(clean, open_at + 1, shut - 1);
        let last = re(&format!(r"({IDENT})\s*(?:\+\+|\+=\s*1)\s*;\s*\Z|\+\+\s*({IDENT})\s*;\s*\Z")).search(region, 0);
        if let Some(l) = last {
            let c = grp(region, &l, 1).filter(|c| !c.is_empty()).or_else(|| grp(region, &l, 2)).unwrap();
            out.push((c.to_vec(), open_at, Some(shut)));
        }
    }
    out
}

/// `_named(source, counter, k, local, open_at, hits)`.
fn named(source: &[char], counter: &[char], k: &[char], local: &str, open_at: usize, hits: &[(usize, usize)]) -> Text {
    let line = source[..open_at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let mut indent: String = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    indent.push_str("  ");
    let mut edits = vec![(open_at + 1, open_at + 1, cs(&format!("\n{indent}s32 {local} = {} * {};", counter.iter().collect::<String>(), k.iter().collect::<String>())))];
    for &(a, b) in hits {
        edits.push((open_at + 1 + a, open_at + 1 + b, cs(local)));
    }
    edit(source, &edits)
}

type Counts = Vec<(Text, Vec<(usize, usize)>)>;

fn push_count(counts: &mut Counts, k: &[char], span: (usize, usize)) {
    match counts.iter_mut().find(|(n, _)| n == k) {
        Some((_, v)) => v.push(span),
        None => counts.push((k.to_vec(), vec![span])),
    }
}

/// `_shared(source, clean, counter, open_at, body, seen)`.
fn shared(source: &[char], clean: &[char], counter: &[char], open_at: usize, body: &[char], seen: &mut Vec<(usize, Text, bool)>) -> R<Vec<(String, Text)>> {
    let c = e(counter);
    let writes = re(&format!(r"(?:\+\+|--)\s*{c}\b|(?<![\w.>&])\b{c}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))")).find_all(body);
    // a `do` loop steps at the end of its body, after every reading; a `for` steps in its header
    if writes.len() > 1 || (!writes.is_empty() && fullmatch(&[&cs(r"[^;{}]*;\s*\}?\s*")], 0, slice_from(body, writes[0][0].unwrap())).is_none()) {
        return Ok(vec![]);
    }
    if re(&format!(r"(?<![\w&])&\s*{c}\b")).search(clean, 0).is_some() {
        return Ok(vec![]);
    }
    // not after an operator that binds the counter first
    let pattern = re(&format!(r"(?<![\w.>])\b{c}\s*\*\s*({NUMBER})\b(?!\s*[\w(\[.])"));
    let mut counts: Counts = vec![];
    for hit in pattern.find_all(body) {
        let before = rstrip(slice(body, 0, hit[0].unwrap()));
        if matches!(before.last(), Some('*' | '/' | '%' | '~' | '!' | ')')) {
            continue;
        }
        push_count(&mut counts, grp(body, &hit, 1).unwrap(), (hit[0].unwrap(), hit[1].unwrap()));
    }
    let mut out = vec![];
    for (k, hits) in &counts {
        let value = number(k)?;
        let local = format!("{}_x{value}", counter.iter().collect::<String>());
        if hits.len() < 2 || value < 2 || seen.contains(&(open_at, k.clone(), true)) || re(&format!(r"\b{local}\b")).search(clean, 0).is_some() {
            continue;
        }
        if !writes.is_empty() && hits.last().unwrap().0 > writes[0][0].unwrap() {
            continue;
        }
        seen.push((open_at, k.clone(), true));
        out.push((SHARED.to_string(), named(source, counter, k, &local, open_at, hits)));
    }
    Ok(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    // The old fallback raises on suffixed literals. Keep this family's output
    // empty when signed staging cannot preserve the multiplier's C type.
    variants_checked(source, name).unwrap_or_default()
}

fn variants_checked(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen: Vec<(usize, Text, bool)> = vec![];
    for (counter, open_at, shut) in loops(clean, part.opening + 1, part.end) {
        let Some(shut) = shut else { continue };
        if re(r"\bcontinue\b").search(slice(clean, open_at, shut), 0).is_some() {
            continue;
        }
        let body = slice(clean, open_at + 1, shut - 1);
        let c = e(&counter);
        let pattern = re(&format!(r"(?<![\w.>])\b{c}\s*\*\s*({NUMBER})\b(?!\s*[\w(\[])"));
        let mut counts: Counts = vec![];
        for hit in pattern.find_all(body) {
            push_count(&mut counts, grp(body, &hit, 1).unwrap(), (hit[0].unwrap(), hit[1].unwrap()));
        }
        for (k, hits) in &counts {
            if hits.len() != 1 {
                continue;
            }
            let value = number(k)?;
            if value < 2 || seen.contains(&(open_at, k.clone(), false)) {
                continue;
            }
            seen.push((open_at, k.clone(), false));
            let local = format!("{}_x{value}", counter.iter().collect::<String>());
            if re(&format!(r"\b{local}\b")).search(clean, 0).is_some() {
                continue;
            }
            out.push((FAMILY.to_string(), named(source, &counter, k, &local, open_at, hits)));
        }
        out.extend(shared(source, clean, &counter, open_at, body, &mut seen)?);
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_scaled_index_local.variants" => {
            let out = variants(&text(a[0]), &text(a[1]));
            Some(list(&out, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(void) {
    s32 i;
    for (i = 0; i < 8; i++) {
        use(i * 12);
        use(i * 0xC8U);
    }
}";

    #[test]
    fn unsupported_literals_return_an_empty_answer_without_requesting_fallback() {
        for literal in ["0xC8U", "200UL", "200l", "0310", "340282366920938463463374607431768211456"] {
            let input = SOURCE.replace("0xC8U", literal);
            let wire = input.chars().map(|c| format!("{:x}", u32::from(c))).collect::<Vec<_>>().join(".");
            let answered = dispatch("loop_scaled_index_local.variants", &[&wire, "66"]);
            assert_eq!(answered.as_deref(), Some("[]"), "{literal}");
        }
    }

    #[test]
    fn still_emits_candidates_for_supported_products() {
        let source = cs(&SOURCE.replace("0xC8U", "0xC8"));
        let out = variants(&source, &cs("f"));
        assert_eq!(out.len(), 2);
        assert!(out.iter().any(|(_, child)| child.iter().collect::<String>().contains("s32 i_x200 = i * 0xC8;")));
    }
}
