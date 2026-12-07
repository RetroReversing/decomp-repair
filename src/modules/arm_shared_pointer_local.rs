//! Two neighbouring statement runs that each reach one global through m2c's accessor spelling
//! (`*((u8 *) inline_fn((char *) (&D_X), k))`), written through one pointer local assigned at the head of each run.
//!
//! A pointer local assigned twice is one global pseudo; it takes the register an argument copy prefers (`$a0` when one
//! run passes it to a call) in every run, where per-run constant addresses each get a block-local register. That
//! register is what keeps jump2's cross-jumping from merging a run's final store with another arm's identical store
//! (a 771-instruction menu state machine: the `else` arm's `sb v0,2(a0)` stayed apart from two `sb v0,2(v1)` arms,
//! 1205 -> 935). One child per pair of runs at most `SPAN` lines apart (at most `LIMIT`).
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_shared_pointer_local",
    families: &["arm_shared_pointer_local"],
    needs: &["source", "name"],
    order: 431,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_shared_pointer_local";
const LOCAL: &str = "arm_ptr";
const PREFIX: &str = "inline_fn((char *) (&";
const SPAN: usize = 20;
const LIMIT: usize = 12;

/// The globals a line reaches through the accessor spelling, with how many times.
fn globals(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = line;
    while let Some(p) = rest.find(PREFIX) {
        let after = &rest[p + PREFIX.len()..];
        let n = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len());
        if after[n..].starts_with("), ") && n > 0 {
            out.push(after[..n].to_string());
        }
        rest = &after[n..];
    }
    out
}

struct Run {
    global: String,
    lines: Vec<usize>,
}

fn function_open(lines: &[&str], name: &str) -> Option<usize> {
    let head = lines.iter().position(|l| {
        l.contains(&format!("{name}(")) && !l.trim_end().ends_with(';') && !l.trim_start().starts_with("//")
    })?;
    (head..lines.len()).find(|&i| lines[i].contains('{'))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let name: String = name.iter().collect();
    if !src.contains(PREFIX) || src.contains(LOCAL) {
        return vec![];
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let Some(open) = function_open(&lines, &name) else { return vec![] };
    let mut runs: Vec<Run> = vec![];
    let mut current: Option<(Run, usize)> = None;
    for (i, line) in lines.iter().enumerate().skip(open + 1) {
        let t = line.trim();
        if t.is_empty() || t == "{" || t == "}" {
            continue;
        }
        let g = globals(line);
        let one = !g.is_empty() && g.iter().all(|x| *x == g[0]);
        match (&mut current, one) {
            (Some((run, count)), true) if run.global == g[0] => {
                run.lines.push(i);
                *count += g.len();
            }
            _ => {
                if let Some((run, count)) = current.take() {
                    if count >= 2 {
                        runs.push(run);
                    }
                }
                if one {
                    current = Some((Run { global: g[0].clone(), lines: vec![i] }, g.len()));
                }
            }
        }
    }
    if let Some((run, count)) = current.take() {
        if count >= 2 {
            runs.push(run);
        }
    }
    let mut out = vec![];
    for a in 0..runs.len() {
        for b in a + 1..runs.len() {
            let (ra, rb) = (&runs[a], &runs[b]);
            if ra.global == rb.global || rb.lines[0] - ra.lines[ra.lines.len() - 1] > SPAN {
                continue;
            }
            let mut text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            for run in [ra, rb] {
                let from = format!("{PREFIX}{}), ", run.global);
                let to = format!("inline_fn((char *) {LOCAL}, ");
                for &i in &run.lines {
                    text[i] = text[i].replace(&from, &to);
                }
                let first = run.lines[0];
                let indent: String = lines[first].chars().take_while(|c| c.is_whitespace()).collect();
                text[first] = format!("{indent}{LOCAL} = (u8 *) inline_fn((char *) &{}, 0);\n{}", run.global, text[first]);
            }
            text[open] = format!("{}\n  u8 *{LOCAL};", text[open]);
            out.push((cs(FAMILY), cs(&text.join("\n"))));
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
        "arm_shared_pointer_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_runs_share_one_pointer() {
        let src = cs("s32 f(void)\n{\n  s32 x;\n  if ((*((u8 *) inline_fn((char *) (&D_800BBF0E), 0))) != 0)\n  {\n    *((u8 *) inline_fn((char *) (&D_800BBF0E), -0xA)) = 6;\n    g(1);\n  }\n  else\n  {\n    *((u8 *) inline_fn((char *) (&D_800BBF04), 0)) = (*((u8 *) inline_fn((char *) (&D_800BBF04), 1)));\n    *((s8 *) inline_fn((char *) (&D_800BBF04), 2)) = 0xE;\n  }\n  return 0;\n}\n");
        let v = variants(&src, &cs("f"));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("{\n  u8 *arm_ptr;\n"));
        assert!(t.contains("  arm_ptr = (u8 *) inline_fn((char *) &D_800BBF0E, 0);\n  if ((*((u8 *) inline_fn((char *) arm_ptr, 0))) != 0)"));
        assert!(t.contains("    arm_ptr = (u8 *) inline_fn((char *) &D_800BBF04, 0);\n    *((u8 *) inline_fn((char *) arm_ptr, 0)) = (*((u8 *) inline_fn((char *) arm_ptr, 1)));"));
        assert!(t.contains("*((s8 *) inline_fn((char *) arm_ptr, 2)) = 0xE;"));
        assert!(!t.contains("(&D_800BBF04), 2)"));
    }

    #[test]
    fn one_run_is_left_alone() {
        let src = cs("s32 f(void)\n{\n  *((u8 *) inline_fn((char *) (&D_1), 0)) = *((u8 *) inline_fn((char *) (&D_1), 1));\n  return 0;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
