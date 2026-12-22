//! Rust-only repair: a pointer member dereferenced again and again, staged through an `s32` local that is otherwise
//! dead there: `v = (s32)p->m; ((T *)v)->x = 1;`. IDO `-O2` then loads it into the local's register without growing
//! the frame, which a new local would do, and an assignment inside the expression (a compiler temporary) would too.
//!
//! An IDO 7.1 `-O2` turret function: 200 with three plain `p->m->x` sites, 0 with all three staged (one alone leaves
//! 200, two 10). One child per prefix of the sites, the most first, and one per single site.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 193,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_local_field_stage";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re_m(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect()))
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let chain = r"(?<![\w.>])([A-Za-z_]\w*->([A-Za-z_]\w*))->[A-Za-z_]\w*";
    let found = all(clean, chain, lo, hi);
    let Some(pointer) = found
        .iter()
        .map(|m| m.2[0].clone())
        .find(|p| found.iter().filter(|m| &m.2[0] == p).count() >= 2)
    else {
        return vec![];
    };
    let member = pointer.rsplit("->").next().unwrap_or("").to_string();
    let mut types: Text = header.to_vec();
    types.push('\n');
    types.extend_from_slice(source);
    let declared = all(&types, &format!(r"^[ \t]*(?:struct[ \t]+)?([A-Za-z_]\w*)[ \t]*\*[ \t]*{member}[ \t]*;"), 0, types.len());
    let declared = declared.first().map(|m| m.2[0].clone()).or_else(|| {
        all(&types, &format!(r"[{{;][ \t]*([A-Za-z_]\w*)[ \t]*\*[ \t]*{member}[ \t]*;"), 0, types.len()).first().map(|m| m.2[0].clone())
    });
    let Some(ty) = declared.filter(|t| t != "void") else { return vec![] };
    // Each site: where the statement starts, and the pointer's text in it.
    let sites: Vec<(usize, usize, usize)> = found
        .iter()
        .filter(|m| m.2[0] == pointer)
        .map(|m| {
            let start = clean[..m.0].iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(lo, |i| i + 1);
            let start = start + clean[start..m.0].iter().take_while(|c| c.is_whitespace()).count();
            (start, m.0, m.0 + pointer.chars().count())
        })
        // Only a statement of its own can take another before it.
        .filter(|x| {
            let head = s(&clean[x.0..x.1]);
            !head.starts_with("if") && !head.starts_with("while") && !head.starts_with("for") && !head.starts_with("else")
                && clean[..x.0].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| matches!(c, ';' | '{' | '}'))
        })
        .take(4)
        .collect();
    if sites.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for local in all(clean, r"^[ \t]*(?:s32|u32|int)[ \t]+([A-Za-z_]\w*)[ \t]*;", lo, hi) {
        let local = &local.2[0];
        let word = s(&escape(&cs(local)));
        // Dead at the sites: the local is not named between the first site's statement and the last, nor after without
        // being set first.
        let uses = all(clean, &format!(r"(?<![\w.>]){word}\b"), lo, hi);
        // Staging is used at once, so the local only has to hold nothing live at each site: its next mention after
        // one is a plain assignment, or there is none.
        let live = sites.iter().any(|site| {
            uses.iter().find(|u| u.0 >= site.0).is_some_and(|u| {
                let mut next = clean[u.1..].iter().filter(|c| !c.is_whitespace());
                next.next() != Some(&'=') || next.next() == Some(&'=')
            })
        });
        if live || uses.len() < 2 {
            continue;
        }
        let mut choices: Vec<Vec<usize>> = (1..=sites.len()).rev().map(|n| (0..n).collect()).collect();
        choices.extend((1..sites.len()).map(|i| vec![i]));
        for choice in choices {
            let mut edits: Vec<Edit> = vec![];
            for i in choice {
                let (start, from, to) = sites[i];
                edits.push((start, start, cs(&format!("{local} = (s32){pointer}; "))));
                edits.push((from, to, cs(&format!("(({ty} *){local})"))));
            }
            let item = (cs(FAMILY), edit(source, &edits));
            if !out.contains(&item) {
                out.push(item);
            }
        }
        if out.len() >= 18 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_local_field_stage.variants" => {
            let get = |i: usize| text(a.get(i).copied().unwrap_or("\"\""));
            let v = variants(&get(0), &get(1), &get(2));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_dereferences_go_through_the_dead_local() {
        let src = "typedef struct { Sub *m; } O;\nvoid f(O *o) {\n    s32 v;\n    v = g();\n    if (v) h();\n    o->m->a = 1;\n    o->m->b = 2;\n}\n";
        let out = variants(&cs(src), &cs("f"), &[]);
        assert_eq!(out.len(), 3);
        assert!(s(&out[0].1).contains("    v = (s32)o->m; ((Sub *)v)->a = 1;\n    v = (s32)o->m; ((Sub *)v)->b = 2;\n"));
    }
}
