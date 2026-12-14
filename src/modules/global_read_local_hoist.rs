//! A scalar global that the function only reads, after its last call, read once into a local a statement or more
//! before its first use (`one = D_x; ... a = b = (f32) D_x;` -> the local everywhere).
//!
//! Found on a rotation-matrix builder (KMC GCC 2.7.2, `-G0 -mips3 -mgp32 -mfp32 -O2`, 37 instructions): after the
//! sine and cosine calls it stores `-s`, `s`, eight zeros and then the global `1.0f` four times. The target loads the
//! global (`lui $at; lwc1 $f4`) before the `neg.s`, so the negation took `$f2` and `s` stayed in `$f20`; the saved
//! best read the global where m2c put it, after the zeros, and the negation reused `s`'s register (240). Read into a
//! local just before the negation it was exact (240 -> 0); the matched look-alikes beside it spell it the same way
//! (`one = D_x;` before their stores). `copy_load_hoist` moves only a copy statement's own load, and
//! `constant_read_local_inline` goes the other way.
//!
//! Earlier reads are a hypothesis the judge decides: the rewrite is offered only when the global is declared
//! `extern T name;` with a plain scalar type, every use in the function is a read (no `&`, no assignment, no
//! increment, no index), no call stands between the insertion point and the last use, and the insertion point's block
//! encloses the first use. A store through a pointer between them could still alias the global.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_read_local_hoist",
    families: &["global_read_local_hoist"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_read_local_hoist";
/// Insertion points tried per global, nearest the first use first.
const POINTS: usize = 6;
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_][A-Za-z0-9_]*";
const NOT_CALLS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof", "do", "else"];

type Text = Vec<char>;

fn word_at(t: &[char], end: usize) -> String {
    let start = t[..end].iter().rposition(|c| !(c.is_alphanumeric() || *c == '_')).map_or(0, |p| p + 1);
    t[start..end].iter().collect()
}

/// Positions of calls (`name(` that is not a keyword or an `M2C_` macro) in `t[from..to]`.
fn calls(t: &[char], from: usize, to: usize) -> Vec<usize> {
    finditer(&re(&format!(r"\b{IDENT}\s*\(")), t, from, to)
        .into_iter()
        .filter_map(|h| {
            let (s, e) = (h[0].unwrap(), h[1].unwrap());
            let name: String = t[s..e].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
            (!NOT_CALLS.contains(&name.as_str()) && !name.starts_with("M2C_")).then_some(s)
        })
        .collect()
}

fn next_token(t: &[char], at: usize) -> usize {
    let mut i = at;
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// `variants(source, name)`: for each only-read scalar global, its reads replaced by a local assigned at a few
/// statement starts before the first read.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (open, end) = (part.opening, part.end.saturating_sub(1));
    let before = &clean[..open];
    let all: String = source.iter().collect();
    let decl = re(&format!(r"\bextern\s+((?:(?:unsigned|signed|const|volatile)\s+)*{IDENT})\s+({IDENT})\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for d in finditer(&decl, before, 0, before.len()) {
        let ty: String = before[d[2].unwrap()..d[3].unwrap()].iter().collect();
        let global: String = before[d[4].unwrap()..d[5].unwrap()].iter().collect();
        if ty.contains("volatile") || ty == "void" {
            continue;
        }
        let uses: Vec<(usize, usize)> = finditer(&re(&format!(r"\b{global}\b")), clean, open + 1, end)
            .into_iter()
            .map(|h| (h[0].unwrap(), h[1].unwrap()))
            .collect();
        if uses.is_empty() {
            continue;
        }
        let read_only = uses.iter().all(|&(s, e)| {
            let pre: String = clean[..s].iter().rev().skip_while(|c| c.is_whitespace()).take(2).collect();
            let after = next_token(clean, e);
            let post: String = clean[after..(after + 2).min(clean.len())].iter().collect();
            !pre.starts_with('&')
                && !pre.starts_with("++")
                && !pre.starts_with("--")
                && !post.starts_with('[')
                && !post.starts_with("++")
                && !post.starts_with("--")
                && !(post.starts_with('=') && post != "==")
                && !(post.len() == 2 && post.ends_with('=') && "+-*/%&|^".contains(post.chars().next().unwrap()))
                && !post.starts_with('(')
        });
        let (first, last) = (uses[0].0, uses[uses.len() - 1].1);
        if !read_only || !calls(clean, first, last).is_empty() {
            continue;
        }
        // The statement after the last call before the first read.
        let Some(&call) = calls(clean, open + 1, first).last() else { continue };
        let Some(bound) = clean[call..first].iter().position(|&c| c == ';').map(|p| call + p + 1) else { continue };
        let local = format!("{global}_value");
        if all.contains(&local) {
            continue;
        }
        // Statement starts in (bound - 1, first], with brace and parenthesis depth tracked from the body's opening.
        let (mut depth, mut parens) = (0i32, 0i32);
        let mut depth_at = vec![0i32; clean.len() + 1];
        for (i, &c) in clean.iter().enumerate().take(end).skip(open + 1) {
            depth_at[i] = depth;
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                '(' => parens += 1,
                ')' => parens -= 1,
                _ => {}
            }
            depth_at[i + 1] = depth;
            let _ = parens;
        }
        let decl_like = re(&format!(r"(?:(?:unsigned|signed|const|struct|volatile)\s+)*{IDENT}\s+\**\s*{IDENT}\s*[;=,\[]"));
        let mut points: Vec<usize> = vec![];
        let mut p_depth = 0i32;
        for k in (open + 1)..first {
            let c = clean[k];
            if c == '(' {
                p_depth += 1;
            } else if c == ')' {
                p_depth -= 1;
            }
            if k + 1 < bound || p_depth != 0 || !matches!(c, ';' | '{' | '}') {
                continue;
            }
            let at = k + 1;
            let token = next_token(clean, at);
            if token > first {
                continue;
            }
            let next = word_at(clean, {
                let mut e = token;
                while e < clean.len() && (clean[e].is_alphanumeric() || clean[e] == '_') {
                    e += 1;
                }
                e
            });
            if matches!(next.as_str(), "else" | "while") || decl_like.match_at(clean, token).is_some_and(|_| next != "return" && next != "goto") {
                continue;
            }
            // The point's block must enclose the first read: no brace closes below its depth on the way.
            let here = depth_at[at];
            if (at..first).any(|i| depth_at[i + 1] < here) {
                continue;
            }
            if !points.contains(&token) {
                points.push(token);
            }
        }
        points.reverse();
        points.truncate(POINTS);
        for token in points {
            let line = source[..token].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: Text = source[line..token].to_vec();
            let assign: Text = if indent.iter().all(|c| c.is_whitespace()) {
                let mut a = cs(&format!("{local} = {global};\n"));
                a.extend_from_slice(&indent);
                a
            } else {
                cs(&format!("{local} = {global}; "))
            };
            let mut edits: Vec<(usize, usize, Text)> = vec![(open + 1, open + 1, cs(&format!("\n    {ty} {local};")))];
            edits.push((token, token, assign));
            edits.extend(uses.iter().map(|&(s, e)| (s, e, cs(&local))));
            let entry = (cs(FAMILY), edit(source, &edits));
            if entry.1 != source && !out.contains(&entry) {
                out.push(entry);
            }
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
        "global_read_local_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The saved best of the rotation-matrix builder (240 under its KMC profile).
    const SAVED: &str = r#"f64 func_8005A340(f64);
f64 func_8005A420(f64);
extern f32 D_80079B9C;

void func_8004C724(f32 arg0, void *arg1) {
    f32 __repair_fzero = 0.0f;

    f32 temp_fs0_2;
    f32 temp_fv0;
    f64 temp_fs0;

    temp_fs0 = (f64) arg0;
    temp_fs0_2 = (f32) func_8005A340(temp_fs0);
    temp_fv0 = (f32) func_8005A420(temp_fs0);
    M2C_FIELD_PTR(arg1, f32 *, 0x28) = temp_fv0;
    loop_goto_1:
    {
 M2C_FIELD(arg1, f32 *, 0) = temp_fv0;
    }
    if (0)
    {
        goto loop_goto_1;
    }
    M2C_FIELD(arg1, f32 *, 8) = (f32) -temp_fs0_2;
    { M2C_FIELD_PTR(arg1, f32 *, 0x20) = temp_fs0_2;
    M2C_FIELD(arg1, f32 *, 4) = M2C_FIELD(arg1, f32 *, 0x10) = __repair_fzero;
    M2C_FIELD(arg1, f32 *, 0x3C) = (f32) D_80079B9C; }
    M2C_FIELD(arg1, f32 *, 0xC) = M2C_FIELD(arg1, f32 *, 0x14) = M2C_FIELD(arg1, f32 *, 0x2C) = (f32) D_80079B9C;
}
"#;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_8004C724")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn reads_the_global_before_the_negation() {
        let out = run(SAVED);
        assert!(!out.is_empty() && out.len() <= POINTS, "{out:?}");
        let exact = out.iter().find(|o| {
            o.contains("D_80079B9C_value = D_80079B9C;\n    M2C_FIELD(arg1, f32 *, 8) = (f32) -temp_fs0_2;")
        });
        let exact = exact.unwrap_or_else(|| panic!("{out:?}"));
        assert!(exact.contains("{\n    f32 D_80079B9C_value;"), "{exact}");
        assert!(exact.contains("(f32) D_80079B9C_value; }"), "{exact}");
        assert!(exact.contains("= (f32) D_80079B9C_value;\n}"), "{exact}");
        // Never inside the `if (0)` block, never before the last call.
        for o in &out {
            assert!(!o.contains("{\n        D_80079B9C_value"), "{o}");
            assert!(o.find("D_80079B9C_value = ").unwrap() > o.find("func_8005A420(temp_fs0);").unwrap(), "{o}");
        }
    }

    #[test]
    fn leaves_a_global_written_addressed_or_read_across_a_call() {
        assert!(run(&SAVED.replace("M2C_FIELD(arg1, f32 *, 0x3C) = (f32) D_80079B9C;", "D_80079B9C = 0.0f;")).is_empty());
        assert!(run(&SAVED.replace("(f32) D_80079B9C; }", "*(&D_80079B9C); }")).is_empty());
        let call = SAVED.replace("    M2C_FIELD(arg1, f32 *, 0xC) =", "    func_8005A340(1.0);\n    M2C_FIELD(arg1, f32 *, 0xC) =");
        assert!(run(&call).is_empty());
        assert!(run(&SAVED.replace("extern f32 D_80079B9C;", "extern volatile f32 D_80079B9C;")).is_empty());
    }
}
