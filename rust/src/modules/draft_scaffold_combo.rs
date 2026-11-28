//! draft_scaffold_combo.py: the four draft-scaffolding repairs of one display-list loop, applied together as one child.
//! Domain: `None` ("keep the Python") when `literal_mask_conjunction` answers `None`. A sibling that raises in Python
//! (swallowed there as "proposes nothing") is assumed to answer an empty list in its Rust twin; the differential test checks it.
use super::{conversion_local_inline, literal_mask_conjunction, narrow_copy_reuse, volatile_stack_struct_drop};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "draft_scaffold_combo";
const LIMIT: usize = 12;

#[derive(Clone, Copy)]
enum Pick {
    First,
    Last,
    All,
}

fn children(module: usize, source: &[char], name: &[char], header: &[char]) -> Option<Vec<Text>> {
    let found = match module {
        0 => volatile_stack_struct_drop::variants(source, name),
        1 => conversion_local_inline::variants(source, name, header),
        2 => narrow_copy_reuse::variants(source, name),
        _ => literal_mask_conjunction::variants(source, name)?,
    };
    Some(found.into_iter().map(|(_, t)| t).collect())
}

/// `variants(source, name, header='')`: `[(family, source)]`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut texts: Vec<Text> = vec![source.to_vec()];
    let mut applied = 0;
    for (module, pick) in [Pick::First, Pick::First, Pick::Last, Pick::All].into_iter().enumerate() {
        let mut grown: Vec<Text> = vec![];
        for text in &texts {
            let found: Vec<Text> = children(module, text, name, header)?.into_iter().filter(|c| c != text).collect();
            if found.is_empty() {
                grown.push(text.clone());
                continue;
            }
            match pick {
                Pick::First => grown.push(found[0].clone()),
                Pick::Last => grown.push(found[found.len() - 1].clone()),
                Pick::All => grown.extend(found),
            }
        }
        if grown.iter().any(|t| t != source) && grown != texts {
            applied += 1;
        }
        texts = grown;
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for t in texts {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    }
    Some(if applied >= 2 { out.into_iter().take(LIMIT).collect() } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "draft_scaffold_combo.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let Some(r) = variants(&text(a[0]), &text(a[1]), &header) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
