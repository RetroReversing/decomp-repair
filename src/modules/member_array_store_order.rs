//! A run of constant stores into the elements of an array member (`p->box[0].y = 0.0f; p->box[1].x = K; ...
//! p->box[0].x = L;`), written in memory order: element index first, then the element record's declaration order.
//!
//! m2c writes such a run in the order the target's scheduler left the stores, which is not the order the source had:
//! the first scheduler places independent stores by its own priorities, so the source order is only visible through
//! the constants' loads. A 510-instruction N64 puff-group task (KMC GCC 2.7.2 -O2 -g) was 360 with m2c's order
//! (`[0].y, [1].x, [1].y, [1].z, [0].x, [0].z`) and byte-identical with the stores in offset order, where one model
//! pointer load moved above the 102.4f constant build (hypothesis: a scheduler tie the source order breaks).
//! `member_store_declaration_order` sorts a run with one base only (`p->box[0]`), so it never sees a run that crosses
//! elements; this family sorts the whole `p->box[k].m` run.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::wave3_m_util::{grp, strip};
use super::RustRepairMeta;

const FAMILY: &str = "member_array_store_order";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_array_store_order",
    families: &["member_array_store_order"],
    needs: &["source", "name"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const IDENT: &str = r"[A-Za-z_]\w*";

/// Member names of every struct body in `text`, in declaration order (`f32 x, y, z;` gives x, y, z).
fn layouts(text: &[char]) -> Vec<Vec<String>> {
    let st = re(r"\bstruct\s*\w*\s*\{([^{}]*)\}");
    let br = re(r"\[[^\]]*\]");
    let id = re(IDENT);
    let mut out = vec![];
    for hit in st.find_all(text) {
        let body = grp(text, &hit, 1).unwrap();
        let mut members = vec![];
        for decl in body.split(|&c| c == ';') {
            if strip(decl).is_empty() || decl.contains(&'(') {
                continue;
            }
            let cleaned = super::wave3_m_util::sub(&br, &[], decl, 0);
            for piece in cleaned.split(|&c| c == ',') {
                if let Some(last) = id.find_all(piece).last() {
                    members.push(piece[last[0].unwrap()..last[1].unwrap()].iter().collect());
                }
            }
        }
        if !members.is_empty() {
            out.push(members);
        }
    }
    out
}

struct Store {
    line: usize,
    base: String,
    index: u64,
    member: String,
}

fn parse_index(t: &str) -> Option<u64> {
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

/// A value safe to move past its neighbours: no call, no side effect, no memory read.
fn pure(value: &str) -> bool {
    re(r"\w\s*\(").search(&value.chars().collect::<Vec<_>>(), 0).is_none()
        && !["->", "[", "*", "&", "++", "--", "="].iter().any(|t| value.contains(t))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let lay = layouts(&source[..part.opening.min(source.len())]);
    if lay.is_empty() {
        return vec![];
    }
    let store = re(&format!(
        r"^[ \t]*([^;=\n\[\]]*?{IDENT})\s*\[\s*(\d+|0[xX][0-9A-Fa-f]+)\s*\]\s*\.\s*({IDENT})\s*=(?!=)\s*([^;\n]*);[ \t]*$"
    ));
    let lines: Vec<Vec<char>> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let nl = |end: usize| source[..end.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let (first, last) = (nl(part.opening) + 1, nl(part.end));
    let mut runs: Vec<Vec<Store>> = vec![];
    let mut run: Vec<Store> = vec![];
    for n in first..last.min(lines.len()) {
        let hit = store.match_at(&lines[n], 0);
        let parsed = hit.and_then(|h| {
            let base: String = strip(grp(&lines[n], &h, 1)?).iter().collect();
            let index = parse_index(&grp(&lines[n], &h, 2)?.iter().collect::<String>())?;
            let member: String = grp(&lines[n], &h, 3)?.iter().collect();
            let value: String = grp(&lines[n], &h, 4)?.iter().collect();
            (pure(&value) && !value.contains(&base)).then_some(Store { line: n, base, index, member })
        });
        match parsed {
            Some(s) if run.last().is_none_or(|l| l.base == s.base) => run.push(s),
            other => {
                runs.push(std::mem::take(&mut run));
                run.extend(other);
            }
        }
    }
    runs.push(run);
    let mut out = vec![];
    for run in runs.into_iter().filter(|r| r.len() >= 3) {
        if run.iter().all(|s| s.index == run[0].index) {
            continue; // one element: member_store_declaration_order's case
        }
        let found: Vec<&Vec<String>> = lay.iter().filter(|l| run.iter().all(|s| l.contains(&s.member))).collect();
        if found.len() != 1 {
            continue;
        }
        let order = found[0];
        let pos = |m: &str| order.iter().position(|x| x == m).unwrap();
        let mut keys: Vec<(u64, usize, usize)> = run.iter().map(|s| (s.index, pos(&s.member), s.line)).collect();
        keys.sort();
        if keys.windows(2).any(|w| (w[0].0, w[0].1) == (w[1].0, w[1].1)) {
            continue; // one slot stored twice: the order is the program's
        }
        let sorted: Vec<usize> = keys.iter().map(|k| k.2).collect();
        let slots: Vec<usize> = run.iter().map(|s| s.line).collect();
        if sorted == slots {
            continue;
        }
        let mut new = lines.clone();
        for (slot, from) in slots.iter().zip(&sorted) {
            new[*slot] = lines[*from].clone();
        }
        out.push((FAMILY.chars().collect(), new.join(&'\n')));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_array_store_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const HEAD: &str = "typedef struct { f32 x, y, z; } Vec3;\ntypedef struct { s32 a; Vec3 box[2]; } Obj;\n";

    #[test]
    fn sorts_a_run_across_elements_into_memory_order() {
        let src = format!(
            "{HEAD}void f(Obj *p) {{\n    p->box[0].y = 0.0f;\n    p->box[1].x = 25.6f;\n    p->box[1].y = 102.4f;\n    p->box[1].z = 25.6f;\n    p->box[0].x = -25.6f;\n    p->box[0].z = -25.6f;\n    g(p);\n}}\n"
        );
        let res = variants(&cs(&src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        let want = "    p->box[0].x = -25.6f;\n    p->box[0].y = 0.0f;\n    p->box[0].z = -25.6f;\n    p->box[1].x = 25.6f;\n    p->box[1].y = 102.4f;\n    p->box[1].z = 25.6f;\n    g(p);";
        assert!(t.contains(want), "{t}");
    }

    #[test]
    fn leaves_ordered_runs_calls_and_single_elements_alone() {
        let ordered = format!("{HEAD}void f(Obj *p) {{\n    p->box[0].x = 1.0f;\n    p->box[0].y = 2.0f;\n    p->box[1].x = 3.0f;\n}}\n");
        assert!(variants(&cs(&ordered), &cs("f")).is_empty());
        let call = format!("{HEAD}void f(Obj *p) {{\n    p->box[1].x = h();\n    p->box[0].y = 2.0f;\n    p->box[0].x = 3.0f;\n}}\n");
        assert!(variants(&cs(&call), &cs("f")).is_empty());
        let one = format!("{HEAD}void f(Obj *p) {{\n    p->box[0].z = 1.0f;\n    p->box[0].y = 2.0f;\n    p->box[0].x = 3.0f;\n}}\n");
        assert!(variants(&cs(&one), &cs("f")).is_empty());
    }
}
