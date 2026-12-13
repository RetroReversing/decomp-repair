//! counter_offset_local.py: a byte offset stepped beside a loop counter, written as a local of the loop body.
//! `variants` returns `None` where the Python raises (`int(step, 0)` on a decimal with a leading zero): the caller keeps the Python.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::{int0, strip};
use super::escape;
use crate::pyre::MULTILINE;

const FAMILY: &str = "counter_offset_local";

fn split(text: &[char]) -> Vec<Text> {
    crate::scan::top_pieces(text, &[','], 3).unwrap().iter().map(|p| strip(p).to_vec()).collect()
}

fn rstrip_num(k: &[char]) -> Text {
    let mut k = k.to_vec();
    while matches!(k.last(), Some('u' | 'U' | 'l' | 'L')) {
        k.pop();
    }
    k
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut out = vec![];
    let for_rx = rxf(r"\bfor\s*\(", 0);
    let zero_rx = fm(r"[ \t]*(?P<v>@ID@)\s*=\s*0\s*;[ \t]*", 0);
    let init_rx = fm(r"(?P<v>@ID@)\s*=\s*0", 0);
    let plus_rx = fm(r"(?P<v>@ID@)\s*\+=\s*(?P<k>@NUM@)", 0);
    let one_rx = fm(r"(?:(?P<a>@ID@)\s*\+\+|\+\+\s*(?P<b>@ID@)|(?P<c>@ID@)\s*\+=\s*1)", 0);
    let open_rx = rxf(r"\s*\{", 0);
    let decl_rx_for = |off: &str| rxf(&format!(r"^(?P<lead>[ \t]*)(?P<type>s32|int|u32|unsigned int|long)[ \t]+{off}[ \t]*;[ \t]*\n"), MULTILINE);
    for hit in finditer(&for_rx, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(shut) = close_paren(clean, he - 1) else { continue };
        let head = slice(clean, he, shut - 1);
        let pieces: Vec<&[char]> = head.split(|&c| c == ';').collect();
        if pieces.len() != 3 {
            continue;
        }
        let mut inits = split(pieces[0]);
        let steps = split(pieces[2]);
        let mut before: Option<(usize, usize, Text)> = None;
        if inits.len() == 1 && steps.len() == 2 {
            let rfind = |lo: usize, hi: usize| -> Option<usize> { if hi <= lo { None } else { clean[lo..hi.min(clean.len())].iter().rposition(|&c| c == '\n').map(|i| i + lo) } };
            let Some(line) = rfind(part.opening, hs) else { continue };
            let Some(prev) = rfind(part.opening, line) else { continue };
            if !strip(slice(clean, line, hs)).is_empty() {
                continue;
            }
            let seg = slice(clean, prev + 1, line);
            let Some(c) = zero_rx.match_at(seg, 0) else { continue };
            let v = gn(seg, &c, &zero_rx, "v");
            inits.push([&v[..], &tx(" = 0")[..]].concat());
            before = Some((prev + 1, line + 1, v));
        }
        if inits.len() != 2 || steps.len() != 2 {
            continue;
        }
        let zero: Vec<_> = inits.iter().map(|i| init_rx.match_at(i, 0).map(|c| gn(i, &c, &init_rx, "v"))).collect();
        if zero.iter().any(|z| z.is_none()) {
            continue;
        }
        let names: Vec<Text> = zero.into_iter().map(|z| z.unwrap()).collect();
        let plus: Vec<Option<(Text, Text)>> = steps.iter().map(|x| plus_rx.match_at(x, 0).map(|c| (gn(x, &c, &plus_rx, "v"), gn(x, &c, &plus_rx, "k")))).collect();
        let one: Vec<Option<Text>> = steps
            .iter()
            .map(|x| one_rx.match_at(x, 0).map(|c| gno(x, &c, &one_rx, "a").or_else(|| gno(x, &c, &one_rx, "b")).or_else(|| gno(x, &c, &one_rx, "c")).unwrap()))
            .collect();
        let mut found: Vec<(&(Text, Text), &Text)> = vec![];
        for (p, o) in [(&plus[0], &one[1]), (&plus[1], &one[0])] {
            if let (Some(p), Some(o)) = (p, o) {
                if rstrip_num(&p.1) != tx("1") {
                    found.push((p, o));
                }
            }
        }
        if found.len() != 1 {
            continue;
        }
        let (step, counter) = found[0];
        let (offset, k) = (&step.0, &step.1);
        if !names.contains(offset) || !names.contains(counter) || offset == counter {
            continue;
        }
        match int0(&rstrip_num(k)) {
            Err(()) => return None,
            Ok(Some(v)) if v > 0 && v <= 0x10000 => {}
            _ => continue,
        }
        let Some(body_open) = open_rx.match_at(clean, shut) else { continue };
        let open_at = body_open[1].unwrap() - 1;
        let Some(end) = close(clean, open_at, '{', '}') else { continue };
        let body = slice(clean, open_at + 1, end - 1);
        let (eo, ec) = (st(&escape(offset)), st(&escape(counter)));
        let mention = rxf(&format!(r"(?<![\w.>]){eo}\b"), 0);
        let write = rxf(&format!(r"(?<![\w.>]){eo}\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{eo}\b|(?&)\s*{eo}\b"), 0);
        let counter_write = rxf(&format!(r"(?<![\w.>]){ec}\s*(?:=(?!=)|[-+*/|&^%]=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{ec}\b"), 0);
        if mention.search(body, 0).is_none()
            || write.search(body, 0).is_some()
            || counter_write.search(body, 0).is_some()
            || rxf(r"\b(?:goto|case|default)\b", 0).search(body, 0).is_some()
        {
            continue;
        }
        if let Some(b) = &before {
            if &b.2 != offset {
                continue;
            }
        }
        let region = slice(clean, part.opening + 1, hs);
        let Some(declaration) = decl_rx_for(&eo).search(region, 0) else { continue };
        let gone = (part.opening + 1 + declaration[0].unwrap(), part.opening + 1 + declaration[1].unwrap());
        let start_cut = before.as_ref().map_or(hs, |b| b.0);
        let rest: Text = [slice(clean, part.opening + 1, gone.0), slice(clean, gone.1, start_cut), slice(clean, end, part.end)].concat();
        let indent = indent_at(source, line_start(source, open_at));
        let header_mid = strip(slice(source, he + pieces[0].len() + 1, shut - 1 - pieces[2].len() - 1));
        let header: Text = [&tx("for (")[..], counter, &tx(" = 0; ")[..], header_mid, &tx("; ")[..], counter, &tx("++)")[..]].concat();
        let mut edits = vec![(hs, shut, header)];
        if let Some(b) = &before {
            edits.push((b.0, b.1, vec![]));
        }
        let (k_s, c_s, o_s, i_s) = (st(k), st(counter), st(offset), st(&indent));
        if mention.search(&rest, 0).is_some() {
            let clean_end = &clean[..part.end.min(clean.len())];
            if let Some(after) = mention.search(clean_end, end) {
                let follow = rxf(&format!(r"{eo}\s*=(?!=)"), 0);
                if follow.match_at(slice_from(clean, 0), after[0].unwrap()).is_none() {
                    continue;
                }
            }
            edits.push((open_at + 1, open_at + 1, tx(&format!("\n{i_s}  {o_s} = {c_s} * {k_s};"))));
        } else {
            let ty = st(&declaration_type(clean, &declaration, region.len(), part.opening + 1));
            edits.push((gone.0, gone.1, vec![]));
            edits.push((open_at + 1, open_at + 1, tx(&format!("\n{i_s}  {ty} {o_s} = {c_s} * {k_s};"))));
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Some(out)
}

fn declaration_type(clean: &[char], d: &[Option<usize>], _len: usize, base: usize) -> Text {
    // group 2 (`type`) of the declaration pattern, offset by where the searched region began
    clean[base + d[4].unwrap()..base + d[5].unwrap()].to_vec()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_offset_local.variants" => match variants(&text(a[0]), &text(a[1])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)]))),
        },
        _ => None,
    }
}
