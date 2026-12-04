//! A run of stores `p[K] = v;` to one base at constant indexes, put in index order; and, as one child with that order,
//! a scalar global the run reads declared as an array and read as its first element (`extern s32 g[];` / `g[0]`).
//!
//! Why: an N64 game built with SN GCC 2.8.1 fills a 7-word save snapshot from globals, one of them a score table read
//! as `playerScores[0]`. m2c printed the stores in its own order with `playerScores` as a scalar (395 away).
//! offset_store_order sorts such runs but treats an array read as a barrier, and global_first_element alone picks
//! another global first (120, then 60 and stuck); only the two together match, so they are offered as one child.

use super::pattern_repairs::{group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "index_store_offset_order",
    families: &["index_store_offset_order", "index_store_offset_order_element"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 8;

/// (base, index, value) of a line `base[K] = value;` whose value is a name, a constant-index element or a literal.
fn store(line: &str) -> Option<(String, i64, String)> {
    let shape = re(r"^\s*([A-Za-z_]\w*)\s*\[\s*(\d+)\s*\]\s*=\s*(-?[A-Za-z_]\w*(?:\s*\[\s*\d+\s*\])?|-?\d+)\s*;\s*$");
    let text = cs(line.trim_end_matches('\n'));
    let m = shape.match_at(&text, 0)?;
    let get = |k| group(&text, &m, k).iter().collect::<String>();
    Some((get(1), get(2).parse().ok()?, get(3)))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c == '_' || c.is_alphanumeric())).filter(|w| !w.is_empty())
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let Some(first) = store(lines[i]) else { i += 1; continue };
        let mut run = vec![(i, first)];
        while let Some(next) = lines.get(i + run.len()).and_then(|l| store(l)) {
            if next.0 != run[0].1 .0 || run.iter().any(|(_, s)| s.1 == next.1) || words(&next.2).any(|w| w == run[0].1 .0) {
                break;
            }
            run.push((i + run.len(), next));
        }
        let (start, count) = (i, run.len());
        i += count;
        if count < 3 || lines[start + count - 1].ends_with('\n') == false {
            continue;
        }
        let mut sorted: Vec<usize> = (0..count).collect();
        sorted.sort_by_key(|&k| run[k].1 .1);
        let body = |order: &[usize], swap: Option<&str>| -> String {
            order.iter().map(|&k| {
                let line = lines[start + k];
                match swap {
                    Some(g) if run[k].1 .2.trim_start_matches('-') == g => line.replacen(&format!("= {g};"), &format!("= {g}[0];"), 1)
                        .replacen(&format!("={g};"), &format!("={g}[0];"), 1),
                    _ => line.to_string(),
                }
            }).collect()
        };
        let assemble = |middle: String, decl: Option<(usize, String)>| -> String {
            let mut s = String::with_capacity(text.len() + 8);
            for (k, l) in lines.iter().enumerate() {
                if k == start {
                    s.push_str(&middle);
                } else if k > start && k < start + count {
                    continue;
                } else if let Some((d, ref new)) = decl {
                    s.push_str(if k == d { new } else { l });
                } else {
                    s.push_str(l);
                }
            }
            s
        };
        if sorted != (0..count).collect::<Vec<_>>() {
            out.push((cs("index_store_offset_order"), cs(&assemble(body(&sorted, None), None))));
        }
        // each scalar global the run reads once and nothing else uses, declared as an array and read as `g[0]`
        for (_, (_, _, value)) in &run {
            let g = value.trim_start_matches('-');
            if g.contains('[') || g.chars().next().map_or(true, |c| c.is_ascii_digit()) {
                continue;
            }
            let decl_re = re(&format!(r"^extern\s+([A-Za-z_][\w ]*?)\s+{g}\s*;\s*$"));
            let decls: Vec<usize> = (0..lines.len()).filter(|&k| decl_re.match_at(&cs(lines[k].trim_end_matches('\n')), 0).is_some()).collect();
            let uses = lines.iter().map(|l| words(l).filter(|w| *w == g).count()).sum::<usize>();
            if decls.len() != 1 || uses != 2 {
                continue;
            }
            let d = decls[0];
            let new_decl = lines[d].replacen(&format!(" {g};"), &format!(" {g}[];"), 1);
            out.push((cs("index_store_offset_order_element"), cs(&assemble(body(&sorted, Some(g)), Some((d, new_decl))))));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_store_offset_order.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNAPSHOT: &str = "extern s32 D_80078DC4;\nextern s32 D_8007F90C;\nextern s32 playerScores;\nextern s32 sLevelIndex;\nextern s32 sSoundPage;\ns32 getPageStartValue(void);\n\nvoid f(s32 *save) {\n    save[4] = D_8007F90C;\n    save[6] = sSoundPage;\n    save[7] = sLevelIndex;\n    save[8] = D_80078DC4;\n    save[5] = playerScores;\n    save[9] = getPageStartValue();\n}\n";

    fn run(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect())).collect()
    }

    #[test]
    fn sorts_the_run_and_offers_the_element_read_with_it() {
        let out = run(SNAPSHOT);
        let sorted = "    save[4] = D_8007F90C;\n    save[5] = playerScores;\n    save[6] = sSoundPage;\n    save[7] = sLevelIndex;\n    save[8] = D_80078DC4;\n    save[9] = getPageStartValue();\n";
        assert!(out.iter().any(|(f, t)| f == "index_store_offset_order" && t.contains(sorted)));
        let element = out.iter().find(|(f, t)| f == "index_store_offset_order_element" && t.contains("save[5] = playerScores[0];\n    save[6]")).unwrap();
        assert!(element.1.contains("extern s32 playerScores[];\n") && element.1.contains("extern s32 sSoundPage;\n"));
    }

    #[test]
    fn leaves_short_runs_mixed_bases_and_self_reads() {
        assert!(run("void f(s32 *p) {\n    p[2] = a;\n    p[1] = b;\n}\n").is_empty());
        assert!(run("void f(s32 *p, s32 *q) {\n    p[2] = a;\n    q[1] = b;\n    p[0] = c;\n}\n").is_empty());
        assert!(run("void f(s32 *p) {\n    p[2] = a;\n    p[1] = p[0];\n    p[0] = c;\n}\n").is_empty());
    }
}
