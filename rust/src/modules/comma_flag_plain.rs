//! comma_flag_plain: m2c's flag read through a comma-expression copy, written as the plain flag the source had.
//!
//! ```text
//! s32 f;                                       u16 f;
//! f = 0;                                       f = 0;
//! if (p != NULL) {                             if (p != NULL) {
//!     if ((k == 1) || ((v = 0 & 0xFFFF,            if ((k == 1) || ((X) && (Y))) {
//!             (X)) && (v = 0 & 0xFFFF, (Y)))) {        f = 1;
//!         f = 1;                       ->          }
//!         goto join;                           }
//!     }                                        if (f == 0) {
//! } else {
//! join:
//!     v = f & 0xFFFF;
//! }
//! if (v == 0) {
//! ```
//!
//! m2c sees the flag's halfword copy (`andi $v0, $a1, 0xffff`, the value the test reads) on the paths that reach the
//! test, and writes it as a second variable set inside the condition's commas and after a label. The source tested
//! the flag itself: a `u16` flag set to 1 when the condition holds. A 2011-instruction N64 player update (SN GCC
//! 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 1090 -> 810 with the `u16` flag. Taken only when the flag is assigned
//! nothing but 0 and 1 (one of them before the `if`, so a failed condition leaves it 0 as the comma copies did) and
//! the copy is read only by the test. Offered with the flag retyped `u16` and with its own type. Proposals; the byte
//! judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "comma_flag_plain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 180,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

fn words(s: &str, w: &str) -> Vec<usize> {
    let b = s.as_bytes();
    let wordc = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    s.match_indices(w)
        .map(|(k, _)| k)
        .filter(|&k| (k == 0 || !wordc(b[k - 1])) && (k + w.len() >= b.len() || !wordc(b[k + w.len()])))
        .collect()
}

/// `cond` with every `(v = E, (X))` written `(X)`; `None` when a copy has another shape.
fn strip_copies(cond: &str, v: &str) -> Option<String> {
    let mut s = cond.to_string();
    let pat = format!("({v} = ");
    while let Some(open) = s.find(&pat) {
        let b = s.as_bytes();
        // the comma ending the assignment, and the parenthesis closing `(v = E, ...)`
        let mut depth = 0i32;
        let mut comma = None;
        let mut close = None;
        for (k, &c) in b.iter().enumerate().skip(open) {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(k);
                        break;
                    }
                }
                b',' if depth == 1 && comma.is_none() => comma = Some(k),
                _ => {}
            }
        }
        let (comma, close) = (comma?, close?);
        let rest = s[comma + 1..close].trim().to_string();
        if !(rest.starts_with('(') && rest.ends_with(')')) {
            return None;
        }
        s = format!("{}{}{}", &s[..open], rest, &s[close + 1..]);
    }
    Some(s)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let next = |k: usize| (k + 1..clean.len()).find(|&m| !clean[m].trim().is_empty());
    let prev = |k: usize| (0..k).rev().find(|&m| !clean[m].trim().is_empty());
    let mut output = Vec::new();
    for (li, line) in clean.iter().enumerate() {
        let Some(label) = line.trim().strip_suffix(':') else { continue };
        if !is_ident(label) || label == "default" {
            continue;
        }
        // `} else {` / `L:` / `v = f & 0xFFFF;` / `}` / `if (v == 0) {`
        let (Some(e), Some(a)) = (prev(li), next(li)) else { continue };
        let Some(c) = next(a) else { continue };
        let Some(t) = next(c) else { continue };
        if clean[e].trim() != "} else {" || clean[c].trim() != "}" {
            continue;
        }
        let Some((v, rhs)) = clean[a].trim().strip_suffix(';').and_then(|s| s.split_once(" = ")) else { continue };
        let f = rhs.strip_suffix(" & 0xFFFF").unwrap_or(rhs);
        if !is_ident(v) || !is_ident(f) || v == f {
            continue;
        }
        let test = clean[t].trim();
        if test != format!("if ({v} == 0) {{") && test != format!("if ({v} != 0) {{") {
            continue;
        }
        // the goto: `f = 1;` then `goto L;`, inside the `if` whose condition holds the copies
        let goto = format!("goto {label};");
        let gotos: Vec<usize> = (0..clean.len()).filter(|&k| clean[k].trim() == goto).collect();
        let [g] = gotos[..] else { continue };
        let Some(set) = prev(g) else { continue };
        if clean[set].trim() != format!("{f} = 1;") {
            continue;
        }
        let Some(h) = prev(set) else { continue };
        let Some(cond) = clean[h].trim().strip_prefix("if (").and_then(|x| x.strip_suffix(") {")) else { continue };
        if lines[h].trim() != clean[h].trim() || !cond.contains(&format!("({v} = ")) {
            continue;
        }
        let Some(plain) = strip_copies(cond, v) else { continue };
        // v is read nowhere else; f is only ever 0 or 1, and 0 before the `if`
        let v_lines: Vec<usize> = (0..clean.len()).filter(|&k| !words(clean[k], v).is_empty()).collect();
        let declares_v = |k: usize| clean[k].trim().ends_with(&format!(" {v};")) && !clean[k].contains('=');
        if v_lines.iter().any(|&k| k != h && k != a && k != t && !declares_v(k)) {
            continue;
        }
        let mut zero_before = false;
        let mut decl = None;
        let mut ok = true;
        for (k, l) in clean.iter().enumerate() {
            for at in words(l, f) {
                let rest = l[at + f.len()..].trim_start();
                if rest.starts_with('=') && !rest.starts_with("==") {
                    let value = rest[1..].trim().trim_end_matches(';').trim();
                    match value {
                        "0" if k < h => zero_before = true,
                        "0" | "1" => {}
                        _ => ok = false,
                    }
                } else if rest.starts_with(';') && l.trim() == format!("s32 {f};") {
                    decl = Some(k);
                } else if rest.starts_with("++") || rest.starts_with("--") || rest.starts_with("+=") || rest.starts_with("-=") || rest.starts_with("|=") {
                    ok = false;
                }
            }
        }
        if !ok || !zero_before {
            continue;
        }
        for retype in [true, false] {
            if retype && decl.is_none() {
                continue;
            }
            let mut out: Vec<String> = Vec::new();
            for (k, l) in lines.iter().enumerate() {
                let indent: String = l.chars().take_while(|ch| ch.is_whitespace()).collect();
                if Some(k) == decl && retype {
                    out.push(format!("{indent}u16 {f};"));
                } else if k == h {
                    out.push(format!("{indent}if ({plain}) {{"));
                } else if k == g || k == li || k == a || k == c {
                    continue;
                } else if k == e {
                    out.push(format!("{indent}}}"));
                } else if k == t {
                    out.push(l.replacen(&format!("({v} "), &format!("({f} "), 1));
                } else {
                    out.push(l.to_string());
                }
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(out.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_flag_plain.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(S *p, s32 k) {\n    s32 fl;\n    s32 v;\n    fl = 0;\n    if (p != NULL) {\n        if ((k == 1) || ((v = 0 & 0xFFFF, (T[k] == 1)) && (v = 0 & 0xFFFF, (k != 2)))) {\n            fl = 1;\n            goto join;\n        }\n    } else {\njoin:\n        v = fl & 0xFFFF;\n    }\n    if (v == 0) {\n        g();\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_the_flag_plain_and_retyped() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        let want = "void f(S *p, s32 k) {\n    u16 fl;\n    s32 v;\n    fl = 0;\n    if (p != NULL) {\n        if ((k == 1) || ((T[k] == 1) && (k != 2))) {\n            fl = 1;\n        }\n    }\n    if (fl == 0) {\n        g();\n    }\n}\n";
        assert_eq!(t[0], want);
        assert_eq!(t[1], want.replace("u16 fl;", "s32 fl;"));
    }

    #[test]
    fn declines_a_flag_with_other_values_or_no_zero_before() {
        assert!(texts(&SOURCE.replace("    fl = 0;\n", "")).is_empty());
        assert!(texts(&SOURCE.replace("    fl = 0;\n", "    fl = 0;\n    fl = 3;\n")).is_empty());
    }
}
