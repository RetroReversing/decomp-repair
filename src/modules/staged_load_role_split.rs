//! Split a staged load away from a reused difference local while carrying the earlier difference in the shared result.
//! In a 201-instruction N64 function, the combined rewrite scored 15 → 0 with KMC GCC 2.7.2 at -O1.
//! Splitting the load without sharing the earlier difference changed allocation in the first arm and scored 165.
use super::arm_block_support::{brace_pairs, indentation};
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "staged_load_role_split";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 185,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn scalar_global(part: &View, name: &str, kind: &str) -> bool {
    let declaration = re_m(&format!(r"^[ \t]*extern\s+{kind}\s+{name}\s*;"));
    // A second declaration could change what the store and read-back refer to.
    let binding = re(&format!(r"\b{IDENT}\s+\**\s*{name}\b\s*(?:[=;,\[)]|$)"));
    declaration.search(&part.clean[..part.opening], 0).is_some()
        && binding.find_all(&part.clean).len() == 1
}

fn decl_for<'a>(locals: &'a [Decl], part: &View, name: &[char], before: usize) -> Option<&'a Decl> {
    locals.iter().find(|decl| {
        decl.name(part) == name
            && decl.end <= before
            && re(r"\b(?:s32|u32|int)\Z")
                .match_at(decl.type_(part), 0)
                .is_some()
            && !part.clean[part.opening + 1..decl.start].contains(&'{')
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    if re_m(r"\b(?:goto|switch)\b|(?:^|[;{}])[ \t]*[A-Za-z_]\w*[ \t]*:")
        .search(body, 0)
        .is_some()
    {
        return vec![];
    }
    let Some(Some(blocks)) = brace_pairs(&part.clean, part.opening as isize, part.end as isize)
    else {
        return vec![];
    };
    let locals = locals_for(&part);
    let at = part.opening + 1;
    if re_m(r"^[ \t]*#\s*define\b")
        .search(&part.clean[..part.opening], 0)
        .is_some()
    {
        return vec![];
    }

    // In this straight-line run, both named globals still hold the values most recently staged into them.
    // The second load has an explicit cast and a side-effect-free address expression.
    let run = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*[^;{{}}]+;\s*({IDENT})\s*=\s*\1\s*;\s*({IDENT})\s*=\s*\(*\s*\*\s*\((s32|u32|int)\s*\*\s*\)\s*[\w() \t+*.-]+;\s*({IDENT})\s*=\s*\3\s*;\s*({IDENT})\s*=\s*(\5)\s*-\s*(\2)\s*;"
    ));
    let mut children = Vec::new();
    for hit in run.find_all(body) {
        let start = at + span(&hit, 0).0;
        if blocks
            .iter()
            .any(|&(open, close)| part.opening < open && open < start && start < close)
        {
            continue;
        }
        let (low, old, len) = (
            group(body, &hit, 1),
            group(body, &hit, 3),
            group(body, &hit, 6),
        );
        if low == old || low == len || old == len {
            continue;
        }
        let Some(low_decl) = decl_for(&locals, &part, low, start) else {
            continue;
        };
        let Some(old_decl) = decl_for(&locals, &part, old, start) else {
            continue;
        };
        let Some(len_decl) = decl_for(&locals, &part, len, start) else {
            continue;
        };
        let kind = group(body, &hit, 4);
        if [low_decl, old_decl, len_decl]
            .iter()
            .any(|d| d.type_(&part) != kind)
        {
            continue;
        }
        let low_global = text(group(body, &hit, 2));
        let high_global = text(group(body, &hit, 5));
        if low_global == high_global
            || !scalar_global(&part, &low_global, &text(kind))
            || !scalar_global(&part, &high_global, &text(kind))
        {
            continue;
        }

        let high_load = &body[span(&hit, 3).1..span(&hit, 5).0];
        if re(&format!(r"\+\+|--|\b{IDENT}\s*\("))
            .search(high_load, 0)
            .is_some()
        {
            continue;
        }
        let old_name = text(old);
        let old_refs = refs(&part, old_decl);
        let [first, call, cursor, load, save] = old_refs.as_slice() else {
            continue;
        };
        if load.0 != at + span(&hit, 3).0 || save.0 > at + span(&hit, 7).0 {
            continue;
        }
        let Some(&(open, close)) = blocks
            .iter()
            .find(|&&(open, close)| part.opening < open && open < first.0 && cursor.1 < close)
        else {
            continue;
        };
        let prefix = &part.clean[part.opening..open];
        let first_diff = re(&format!(r"\b{old_name}\s*=\s*{IDENT}\s*-\s*{IDENT}\s*;"));
        let before_first = rstrip(&part.clean[open..first.0]);
        if !re(r"[;{}]\s*if\s*\([^{};]*\)\s*\Z")
            .search(prefix, 0)
            .is_some()
            || blocks
                .iter()
                .any(|&(o, c)| part.opening < o && o < open && close < c)
            || blocks
                .iter()
                .any(|&(o, c)| open < o && o < first.0 && first.0 < c)
            || !before_first.last().is_some_and(|c| matches!(c, ';' | '{'))
            || first_diff
                .match_at(&part.clean[first.0..close], 0)
                .is_none()
            || re(r"\s*\)\s*;")
                .match_at(&part.clean[call.1..close], 0)
                .is_none()
            || re(&format!(r"\s*\+\s*{IDENT}\s*\)?\s*;"))
                .match_at(&part.clean[cursor.1..close], 0)
                .is_none()
        {
            continue;
        }
        // The earlier branch's difference dies before the shared result is defined.
        let len_refs = refs(&part, len_decl);
        let Some(&(len_start, _)) = len_refs.first() else {
            continue;
        };
        if len_start <= close
            || len_start >= start
            || !rstrip(&part.clean[close..len_start])
                .last()
                .is_some_and(|c| matches!(c, ';' | '}'))
            || re(&format!(r"{IDENT}\s*=\s*{IDENT}\s*-\s*{IDENT}\s*;"))
                .match_at(&part.clean[len_start..start], 0)
                .is_none()
            || blocks
                .iter()
                .any(|&(o, c)| part.opening < o && o < len_start && len_start < c)
        {
            continue;
        }
        let fresh = format!("{old_name}_load");
        if re(&format!(r"\b{fresh}\b"))
            .search(&part.clean, 0)
            .is_some()
        {
            continue;
        }
        let Some(indent) = indentation(source, old_decl.start as isize) else {
            continue;
        };
        let mut decl = vec!['\n'];
        decl.extend(indent);
        decl.extend(cs(&format!("{} {fresh};", text(kind))));
        let mut edits: Vec<Edit> = vec![(old_decl.end, old_decl.end, decl)];
        edits.extend([first, call, cursor].map(|&(s, e)| (s, e, len.to_vec())));
        edits.extend([load, save].map(|&(s, e)| (s, e, cs(&fresh))));
        for (key, replacement) in [(7, cs(&fresh)), (8, low.to_vec())] {
            let (s, e) = span(&hit, key);
            edits.push((at + s, at + e, replacement));
        }
        children.push((FAMILY.to_owned(), edit(source, &edits)));
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt;
    (name == "staged_load_role_split.variants" && args.len() == 2).then(|| {
        fmt::list(
            &variants(&fmt::text(args[0]), &fmt::text(args[1])),
            |(family, child)| fmt::tuple(&[fmt::s(&cs(family)), fmt::s(child)]),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEFORE: &str = r"extern s32 start;
extern s32 end;
extern s32 cursor;

void transfer(s32 *record, s32 begin, s32 limit) {
    s32 reuse;
    s32 length;
    s32 low;
    s32 high;
    if (begin) {
        reuse = limit - begin;
        copy(begin, reuse);
        cursor = (reuse + cursor);
    }
    low = record[0];
    high = record[1];
    length = high - low;
    copy(low, length);
    low = record[2];
    start = low;
    reuse = (*(s32 *)(record + 3));
    end = reuse;
    length = end - start;
    copy(low, length);
}
";

    #[test]
    fn splits_load_and_shares_difference_in_one_child() {
        let children = variants(&cs(BEFORE), &cs("transfer"));
        assert_eq!(children.len(), 1);
        let child = text(&children[0].1);
        assert!(child.contains("length = limit - begin;"));
        assert!(child.contains("copy(begin, length);"));
        assert!(child.contains("cursor = (length + cursor);"));
        assert!(child.contains("end = reuse_load;\n    length = reuse_load - low;"));
    }

    #[test]
    fn declines_observable_readbacks_and_overlapping_lifetimes() {
        for altered in [
            BEFORE.replace("extern s32 end;", "extern volatile s32 end;"),
            BEFORE.replace("copy(begin, reuse);", "copy(length, reuse);"),
            BEFORE.replace("end = reuse;", "end = reuse;\n    out = reuse;"),
            BEFORE.replace("record + 3", "bump() + 3"),
        ] {
            assert!(
                variants(&cs(&altered), &cs("transfer")).is_empty(),
                "{altered}"
            );
        }
    }
}
