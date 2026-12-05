//! Fold m2c's rotated sentinel scan back into the `do { if (hit) return 1; p += n; } while (*p != END); return 0;`
//! loop the programmer wrote.
//!
//! m2c renders a test-then-advance scan as a peeled first value plus a `for (;;)` whose `if (v != key)` arm reloads,
//! tests the sentinel and recomputes `v`. Under KMC GCC 2.7.2 `-O2` that form schedules the key's mask and the
//! sentinel constant after the first load instead of before it (4 reordered rows, score 120 on a 20-instruction N64
//! search leaf). Every other library family left the peeled shape alone (prove_chain judged 176 children, none
//! better); the original loop is exact.

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "peeled_scan_do_while",
    families: &["peeled_scan_do_while"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn strip(line: &str, prefix: &str, suffix: &str) -> Option<String> {
    let t = line.trim();
    let rest = t.strip_prefix(prefix)?.strip_suffix(suffix)?;
    Some(rest.trim().to_string())
}

fn split2(text: &str, sep: &str) -> Option<(String, String)> {
    let i = text.find(sep)?;
    let a = text[..i].trim();
    let b = text[i + sep.len()..].trim();
    if a.is_empty() || b.is_empty() {
        return None;
    }
    Some((a.to_string(), b.to_string()))
}

/// One rewrite at the `for (;;)` on line `at`, or None when the loop is not the peeled scan.
fn rewrite(lines: &[&str], at: usize) -> Option<Vec<String>> {
    let indent: String = lines[at].chars().take_while(|c| c.is_whitespace()).collect();
    let mut i = at + 1;
    let head = lines[at].trim();
    if head == "for (;;)" {
        if lines.get(i)?.trim() != "{" {
            return None;
        }
        i += 1;
    } else if head != "for (;;) {" {
        return None;
    }
    let step = lines.get(i)?.trim().to_string();
    let (cursor, _) = split2(step.strip_suffix(';')?, "+=")?;
    let (value, key) = split2(&strip(lines.get(i + 1)?, "if (", ") {")?, "!=")?;
    let (temp, load) = split2(lines.get(i + 2)?.trim().strip_suffix(';')?, "=")?;
    let (temp2, sentinel) = split2(&strip(lines.get(i + 3)?, "if (", ") {")?, "==")?;
    if temp2 != temp || !load.contains(&cursor) {
        return None;
    }
    let miss = strip(lines.get(i + 4)?, "return", ";")?;
    if lines.get(i + 5)?.trim() != "}" {
        return None;
    }
    let (value2, update) = split2(lines.get(i + 6)?.trim().strip_suffix(';')?, "=")?;
    if value2 != value || lines.get(i + 7)?.trim() != "continue;" {
        return None;
    }
    let mut j = i + 8;
    match lines.get(j)?.trim() {
        "} else {" => j += 1,
        "}" if lines.get(j + 1)?.trim() == "else {" => j += 2,
        _ => return None,
    }
    let hit = strip(lines.get(j)?, "return", ";")?;
    if !lines.get(j + 1)?.trim().starts_with('}') {
        return None;
    }
    j += 2;
    if lines.get(j)?.trim() == "break;" {
        j += 1;
    }
    let close = lines.get(j)?.trim();
    let after = close.strip_prefix('}')?.to_string();
    // The update is the first value's expression with the reloaded word in place of the first load.
    let t = update.find(&temp)?;
    let (pre, post) = (&update[..t], &update[t + temp.len()..]);
    // The peeled first value: the nearest earlier `value = expr;` line.
    let mut first = None;
    for k in (0..at).rev() {
        if let Some((name, expr)) = lines[k].trim().strip_suffix(';').and_then(|l| split2(l, "=")) {
            if name == value {
                if expr.starts_with(pre.trim_start()) && expr.ends_with(post.trim_end()) {
                    first = Some((k, expr));
                }
                break;
            }
        }
        if lines[k].contains('{') || lines[k].contains('}') {
            break;
        }
    }
    let (first_line, expr) = first?;
    let mut out: Vec<String> = Vec::new();
    out.extend(lines[..first_line].iter().map(|l| l.to_string()));
    out.extend(lines[first_line + 1..at].iter().map(|l| l.to_string()));
    out.push(format!("{indent}do {{"));
    out.push(format!("{indent}    if ({expr} == {key}) {{"));
    out.push(format!("{indent}        return {hit};"));
    out.push(format!("{indent}    }}"));
    out.push(format!("{indent}    {step}"));
    out.push(format!("{indent}}} while ({load} != {sentinel});"));
    out.push(format!("{indent}return {miss};"));
    if !after.trim().is_empty() {
        out.push(after);
    }
    out.extend(lines[j + 1..].iter().map(|l| l.to_string()));
    Some(out)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for at in 0..lines.len() {
        if !lines[at].trim().starts_with("for (;;)") {
            continue;
        }
        if let Some(new) = rewrite(&lines, at) {
            let candidate: Vec<char> = new.join("\n").chars().collect();
            if candidate != source {
                out.push((cs("peeled_scan_do_while"), candidate));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "peeled_scan_do_while.variants" => {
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
    fn folds_peeled_scan_into_do_while() {
        let src = "\
s32 find(s32 arg0) {
    s32 v;
    char *p;
    u16 t;

    p = table[index];
    v = *(u16 *)p - 1;
    mask = arg0 & 0xFFFF;
for (;;)
{
    p += 8;
    if (v != mask) {
        t = *(u16 *)p;
        if (t == 0xFF) {
            return 0;
        }
        v = t - 1;
        continue;
    }
    else {
    return 1;
}
break;
}}
";
        let out = variants(&cs(src), &cs("find"));
        assert_eq!(out.len(), 1);
        let got: String = out[0].1.iter().collect();
        assert!(got.contains("do {\n    if (*(u16 *)p - 1 == mask) {\n        return 1;\n    }\n    p += 8;\n} while (*(u16 *)p != 0xFF);\nreturn 0;\n}\n"), "{got}");
        assert!(!got.contains("v = *(u16 *)p - 1;"));
        assert!(got.contains("    mask = arg0 & 0xFFFF;\ndo {"));
    }

    #[test]
    fn leaves_other_loops_alone() {
        let src = "void f(void) {\n    for (;;) {\n        g();\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
