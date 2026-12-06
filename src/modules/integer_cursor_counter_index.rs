//! Rust-only repair: an integer cursor stepped beside a loop counter, written as the counter's index.
//!
//! m2c walks a table with an integer-typed cursor that it reduces by hand (`cur = base; ... *(s32 *)(cur + 4) ...;
//! cur += 4;`) beside a counter (`i = 0; ... i += 1;`). GCC's loop pass makes that pointer itself from the index, so the
//! game's source read `*(s32 *)(base + i * 4 + 4)`: a user cursor is one more pseudo, it outranks the others in
//! register allocation and the loop's pointer is not the one the target steps. Written as the index, a 53-instruction
//! N64 resource-table loop (KMC GCC 2.7.2 `-O2 -g`) went 145 -> 0 once the cursor's `+ 4` offset moved into the index
//! expression (the cursor's register order was the only difference left).
//!
//! Conditions: the cursor is set once from an integer local (`cur = base;`), stepped once by a literal (`cur += K;`),
//! written nowhere else and read only as `*(T *)(cur + C)` (or through an `(s8 *)` cast); the counter is set once to 0
//! and stepped once by 1; both are set in a scope that still encloses their first read. A read after the cursor's step
//! but before the counter's (or the reverse) takes the difference into its constant.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "integer_cursor_counter_index",
    families: &["integer_cursor_counter_index"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "integer_cursor_counter_index";
const INT_DECL: &str = r"(?:s32|u32|int|unsigned\s+int|long)";

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn word(name: &str) -> String {
    text(&escape(&cs(name)))
}

fn stmt_starts_cleanly(clean: &[char], pos: usize) -> bool {
    matches!(rstrip(slice(clean, 0, pos)).last(), Some(';' | '{' | '}'))
}

/// Braces never close past the depth at `from` before `to`: a value set at `from` is still in scope at `to`.
fn stays_in_scope(clean: &[char], from: usize, to: usize) -> bool {
    let mut depth = 0i64;
    for &c in &clean[from..to] {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

fn writes(clean: &[char], name: &str, lo: usize, hi: usize) -> Vec<usize> {
    let rx = re(&format!(r"\b{}\s*(?:[-+*/%&|^]=|<<=|>>=|=[^=]|\+\+|--)", word(name)));
    finditer(&rx, clean, lo, hi).iter().map(|m| m[0].unwrap()).collect()
}

fn offset(d: i64) -> String {
    match d {
        0 => String::new(),
        d if d > 0 => format!(" + {d}"),
        d => format!(" - {}", -d),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let step_rx = re(&format!(r"\b({IDENT})\s*\+=\s*(\d+)\s*;"));
    let count_rx = re(&format!(r"\b({IDENT})\s*(?:\+=\s*1|\+\+)\s*;"));
    let mut out = vec![];
    for sm in finditer(&step_rx, clean, lo, hi) {
        let (step_start, step_end) = (sm[0].unwrap(), sm[1].unwrap());
        let cur = text(group(clean, &sm, 1));
        let Ok(k) = text(group(clean, &sm, 2)).parse::<i64>() else { continue };
        if k <= 0 || !stmt_starts_cleanly(clean, step_start) {
            continue;
        }
        let cw = word(&cur);
        // `cur = base;` once, before the step; no other write to the cursor.
        let inits = finditer(&re(&format!(r"\b{cw}\s*=\s*({IDENT})\s*;")), clean, lo, step_start);
        if inits.len() != 1 || !stmt_starts_cleanly(clean, inits[0][0].unwrap()) || writes(clean, &cur, lo, hi).len() != 2 {
            continue;
        }
        let (cur_init_start, cur_init_end) = (inits[0][0].unwrap(), inits[0][1].unwrap());
        let base = text(group(clean, &inits[0], 1));
        if base == cur || re(&format!(r"\b{INT_DECL}\s+{}\b", word(&base))).search(clean, 0).is_none() {
            continue;
        }
        // The base is not written after the cursor takes it.
        if writes(clean, &base, cur_init_end, hi).len() != 0 {
            continue;
        }
        // The cursor's reads: every other mention must sit in `*(T *)(cur + C)`.
        let use_rx = re(&format!(
            r"\*\(\s*([A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?)\s*\*\s*\)\s*\(\s*(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?{cw}\s*\+\s*(\d+)\s*\)"
        ));
        let uses = finditer(&use_rx, clean, cur_init_end, hi);
        let decl_rx = re(&format!(r"\b{INT_DECL}\s+{cw}\s*;"));
        let decls = finditer(&decl_rx, clean, lo, hi);
        let mentions = finditer(&re(&format!(r"\b{cw}\b")), clean, lo, hi);
        let covered = |at: usize| {
            (at >= cur_init_start && at < cur_init_end)
                || (at >= step_start && at < step_end)
                || uses.iter().any(|u| u[0].unwrap() <= at && at < u[1].unwrap())
                || decls.iter().any(|d| d[0].unwrap() <= at && at < d[1].unwrap())
        };
        if uses.is_empty() || mentions.iter().any(|m| !covered(m[0].unwrap())) {
            continue;
        }
        let first_use = uses[0][0].unwrap();
        if first_use < step_end && uses.iter().any(|u| u[0].unwrap() > step_start && u[0].unwrap() < step_end) {
            continue;
        }
        if !stays_in_scope(clean, cur_init_end, first_use) {
            continue;
        }
        // The counter: set to 0 once, stepped by 1 once, both before the first read.
        for cm in finditer(&count_rx, clean, lo, hi) {
            let counter = text(group(clean, &cm, 1));
            if counter == cur || counter == base {
                continue;
            }
            let (cnt_start, cnt_end) = (cm[0].unwrap(), cm[1].unwrap());
            if !stmt_starts_cleanly(clean, cnt_start) || finditer(&count_rx, clean, lo, hi).iter().filter(|o| text(group(clean, o, 1)) == counter).count() != 1 {
                continue;
            }
            let zero = finditer(&re(&format!(r"\b{}\s*=\s*0[uU]?\s*;", word(&counter))), clean, lo, first_use);
            if zero.len() != 1 || writes(clean, &counter, lo, hi).len() != 2 || !stmt_starts_cleanly(clean, zero[0][0].unwrap()) {
                continue;
            }
            if re(&format!(r"\b{INT_DECL}\s+{}\b", word(&counter))).search(clean, 0).is_none() {
                continue;
            }
            if !stays_in_scope(clean, zero[0][1].unwrap(), first_use) || zero[0][1].unwrap() > cnt_start {
                continue;
            }
            // Each read sees the cursor and the counter after however many of their steps ran before it.
            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
            for u in &uses {
                let at = u[0].unwrap();
                let ahead = i64::from(step_end <= at) - i64::from(cnt_end <= at);
                let d = text(group(clean, u, 2)).parse::<i64>().unwrap_or(0) + ahead * k;
                let ty = text(group(clean, u, 1));
                let scale = if k == 1 { counter.clone() } else { format!("{counter} * {k}") };
                edits.push((at, u[1].unwrap(), cs(&format!("*({ty} *)({base} + {scale}{})", offset(d)))));
            }
            for (s, e) in [(cur_init_start, cur_init_end), (step_start, step_end)] {
                edits.push((s, e, vec![]));
            }
            for d in &decls {
                edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
            }
            let cand = edit(source, &edits);
            if cand != source {
                out.push((cs(FAMILY), cand));
            }
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_cursor_counter_index.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(x: &str) -> Vec<char> {
    super::fmt::text(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"void request(void *, s32, s32);
s32 rebase(s32, s32);
s32 func_80029460(s32 arg0, void *arg1, s32 *arg2) {
    s32 hdr;
    s32 cur;
    s32 v;
    u32 i;

    i = 0;
    hdr = arg0;
    if (*(s32 *)arg0 != 0) {
        cur = arg0;
L:
        {
            v = arg0 + *(s32 *)(cur + 4);
            *(s32 *)((s8 *)cur + 4) = v;
            rebase(arg0, v);
            i += 1;
            cur += 4;
        }
        if (i < *(u32 *)hdr) goto L;
    }
    *arg2 = arg0;
    return 1;
}
"#;

    #[test]
    fn writes_the_cursor_as_the_counters_index() {
        let res = variants(&cs(SRC), &cs("func_80029460"));
        let got: Vec<String> = res.iter().map(|(_, t)| text(t)).collect();
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("*(s32 *)(arg0 + i * 4 + 4)"), "{}", got[0]);
        assert!(!got[0].contains("cur"), "{}", got[0]);
        assert!(got[0].contains("i += 1;"), "{}", got[0]);
    }

    #[test]
    fn a_read_after_the_cursors_step_takes_the_difference() {
        let src = SRC.replace("            cur += 4;\n        }", "            cur += 4;\n            v = *(s32 *)(cur + 8);\n        }");
        let got = variants(&cs(&src), &cs("func_80029460"));
        // both steps ran before this read, so it is the counter's index plus its own constant
        assert!(text(&got[0].1).contains("*(s32 *)(arg0 + i * 4 + 8)"), "{}", text(&got[0].1));
    }

    #[test]
    fn leaves_a_cursor_that_escapes_alone() {
        let src = SRC.replace("rebase(arg0, v);", "rebase(cur, v);");
        assert!(variants(&cs(&src), &cs("func_80029460")).is_empty());
    }

    #[test]
    fn leaves_a_pointer_base_alone() {
        let src = SRC.replace("s32 func_80029460(s32 arg0,", "s32 func_80029460(s32 *arg0,");
        assert!(variants(&cs(&src), &cs("func_80029460")).is_empty());
    }
}
