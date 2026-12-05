//! loop_pointer_index_split: a record pointer built from the loop counter (`g = base + i;`) gets a counter of its
//! own, stepped first, and the loop's counter step moves after the other induction steps
//! (`i++; right += 0x200;` -> `k++; right += 0x200; i++;`, `k = 0;` beside `i = 0;`, `k` declared beside `i`).
//!
//! SN GCC 2.8.1 (a 301-instruction N64 glyph-table builder, two `while (1) { if (i < N) { ...; } else break; }`
//! loops writing eight halfwords of `g = table + i` and a second induction `right += 0x200`): loop.c inserts the
//! reduced pointer's step just before the increment of the biv the pointer is a giv of. With `g` a giv of `i` the
//! loop end is `g += 16; i++; right += 0x200` and the `j`'s delay slot takes `right`; written `right += 0x200; i++`
//! instead, sched1 hoists `right`'s step among the stores (540). The target has `g += 16; right += 0x200; j; i++`:
//! with `g` a giv of its own counter `k` (eliminated after reduction, it costs no instruction) stepped first, the
//! pointer step lands where `k++` was and `i++` is last. Each loop 40 -> 20 -> 0. No family split the pointer's
//! index from the counter.
use super::csource::find;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "loop_pointer_index_split";
const LIMIT: usize = 16;
const NAMES: &[&str] = &["k", "j", "n", "idx", "row"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// One line of the function body: (start, end incl. newline, text without the newline).
type Line = (usize, usize, String);

fn lines(source: &[char], a: usize, b: usize) -> Vec<Line> {
    let mut out = Vec::new();
    let mut s = a;
    for i in a..b {
        if source[i] == '\n' {
            out.push((s, i + 1, source[s..i].iter().collect()));
            s = i + 1;
        }
    }
    if s < b {
        out.push((s, b, source[s..b].iter().collect()));
    }
    out
}

fn full(p: &str, text: &str) -> Option<Vec<String>> {
    let t = cs(text);
    let m = re(p).match_at(&t, 0)?;
    if m[1]? != t.len() {
        return None;
    }
    Some((0..m.len() / 2).map(|k| match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => t[a..b].iter().collect(),
        _ => String::new(),
    }).collect())
}

fn indent(text: &str) -> String {
    text.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

fn word_in(src: &str, w: &str) -> bool {
    let t = cs(src);
    re(&format!(r"\b{}\b", w)).search(&t, 0).is_some()
}

/// One loop: the pointer line, the counter-step line, how many step lines follow it, the counter's `= 0` line.
struct Site {
    counter: String,
    ptr: usize,
    step: usize,
    steps: usize,
    init: usize,
}

fn sites(ls: &[Line]) -> Vec<Site> {
    let mut out = Vec::new();
    for (a, l) in ls.iter().enumerate() {
        let Some(g) = full(r"[ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*([^;=]+?)[ \t]*\+[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*", &l.2) else {
            continue;
        };
        let (p, i) = (&g[1], &g[3]);
        if p == i {
            continue;
        }
        let step_rx = format!(r"[ \t]*(?:{i}[ \t]*\+\+|\+\+[ \t]*{i}|{i}[ \t]*\+=[ \t]*1)[ \t]*;[ \t]*");
        let Some(b) = (a + 1..ls.len()).find(|&b| full(&step_rx, &ls[b].2).is_some()) else {
            continue;
        };
        let mut n = 0;
        while b + 1 + n < ls.len() {
            match full(r"[ \t]*([A-Za-z_]\w*)[ \t]*(?:\+=|-=)[ \t]*[^;]+;[ \t]*", &ls[b + 1 + n].2) {
                Some(s) if s[1] != *i && s[1] != *p => n += 1,
                _ => break,
            }
        }
        if n == 0 {
            continue;
        }
        let init_rx = format!(r"[ \t]*{i}[ \t]*=[ \t]*0[ \t]*;[ \t]*");
        let Some(z) = (0..a).rev().find(|&z| full(&init_rx, &ls[z].2).is_some()) else {
            continue;
        };
        out.push(Site { counter: i.clone(), ptr: a, step: b, steps: n, init: z });
    }
    out
}

fn rewrite(source: &[char], ls: &[Line], chosen: &[&Site], k: &str) -> Option<Vec<char>> {
    let counter = &chosen[0].counter;
    let decl_rx = format!(r"([ \t]*)([A-Za-z_][\w \t]*?)[ \t]+{counter}[ \t]*;[ \t]*");
    let decl = ls.iter().position(|l| full(&decl_rx, &l.2).is_some())?;
    let dg = full(&decl_rx, &ls[decl].2)?;
    let mut text: Vec<String> = ls.iter().map(|l| l.2.clone()).collect();
    let mut after: Vec<Vec<String>> = vec![vec![]; ls.len()];
    after[decl].push(format!("{}{} {};", dg[1], dg[2], k));
    for s in chosen {
        let line = &ls[s.ptr].2;
        let cut = line.rfind(counter.as_str())?;
        text[s.ptr] = format!("{}{}{}", &line[..cut], k, &line[cut + counter.len()..]);
        let ind = indent(&ls[s.step].2);
        let step_line = ls[s.step].2.clone();
        text[s.step] = format!("{ind}{k}++;");
        let last = s.step + s.steps;
        after[last].push(step_line);
        let zi = indent(&ls[s.init].2);
        let init_line = format!("{zi}{k} = 0;");
        if !after[s.init].contains(&init_line) {
            after[s.init].push(init_line);
        }
    }
    let (a, b) = (ls[0].0, ls[ls.len() - 1].1);
    let mut out: Vec<char> = source[..a].to_vec();
    for (i, l) in ls.iter().enumerate() {
        out.extend(text[i].chars());
        if l.1 > l.0 && source[l.1 - 1] == '\n' {
            out.push('\n');
        }
        for extra in &after[i] {
            out.extend(extra.chars());
            out.push('\n');
        }
    }
    out.extend_from_slice(&source[b..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((a, b)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[a..b].iter().collect();
    if !body.contains("++") && !body.contains("+= 1") {
        return vec![];
    }
    let Some(k) = NAMES.iter().find(|n| !word_in(&body, n)) else {
        return vec![];
    };
    let ls = lines(source, a, b);
    let found = sites(&ls);
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push = |chosen: Vec<&Site>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if let Some(t) = rewrite(source, &ls, &chosen, k) {
            if t != source && !out.iter().any(|(_, o)| *o == t) && out.len() < LIMIT {
                out.push((cs(FAMILY), t));
            }
        }
    };
    let mut counters: Vec<&String> = found.iter().map(|s| &s.counter).collect();
    counters.dedup();
    for c in counters {
        let group: Vec<&Site> = found.iter().filter(|s| &s.counter == c).collect();
        if group.len() > 1 {
            push(group.clone(), &mut out);
        }
        for s in group {
            push(vec![s], &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_pointer_index_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const TWO: &str = "void f(void) {\n    u32 i;\n    s32 right;\n    T *g;\n\n    i = 0;\n    right = 0x200;\n    while (1) {\n        if (i < 26) {\n            g = tab + i;\n            g->x = i * 8;\n            g->s1 = right;\n            i++;\n            right += 0x200;\n        } else {\n            break;\n        }\n    }\n    i = 0;\n    right = 0x200;\n    while (1) {\n        if (i < 10) {\n            g = tab2 + i;\n            g->s1 = right;\n            i++;\n            right += 0x200;\n        } else {\n            break;\n        }\n    }\n}\n";

    #[test]
    fn splits_the_pointer_index_and_steps_the_counter_last() {
        let out = all(TWO);
        assert_eq!(out.len(), 3);
        let both = &out[0];
        assert!(both.contains("    u32 i;\n    u32 k;\n"));
        assert_eq!(both.matches("    i = 0;\n    k = 0;\n").count(), 2);
        assert!(both.contains("g = tab + k;"));
        assert!(both.contains("g = tab2 + k;"));
        assert_eq!(both.matches("            k++;\n            right += 0x200;\n            i++;\n").count(), 2);
        assert!(both.contains("g->x = i * 8;"));
        // one loop alone
        assert!(out[1].contains("g = tab + k;") && out[1].contains("g = tab2 + i;"));
        assert_eq!(out[1].matches("k = 0;").count(), 1);
    }

    #[test]
    fn needs_a_second_step_after_the_counter() {
        let src = "void f(void) {\n    u32 i;\n    T *g;\n    i = 0;\n    while (i < 4) {\n        g = tab + i;\n        g->x = 1;\n        i++;\n    }\n}\n";
        assert!(all(src).is_empty());
    }

    #[test]
    fn picks_an_unused_name() {
        let src = TWO.replace("T *g;", "T *g;\n    s32 k;");
        let out = all(&src);
        assert!(out[0].contains("u32 j;") && out[0].contains("g = tab + j;"));
    }
}
