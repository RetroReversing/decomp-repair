//! Rust-only repair: one relation inside an `&&`/`||` test written the other way round, `A < B` as `B > A`.
//!
//! `relational_operand_mirror` mirrors a test that is a single comparison and leaves compound tests alone. GCC expands
//! each conjunct's operands left to right, so in a chain like `if (w < z && D / 4 - w < p->z && ...)` the side written
//! first decides which load (a global's `lui`/`lw`, a reloaded pointer) the first scheduler sees first, and with it
//! where a `bltzl` lands among the loads. In a 1,537-instruction N64 draw routine (a PSX port, SN64 GCC 2.7.2 `-O2`)
//! two such culling tests `D_A / 4 - w < cam->view.z` written `cam->view.z > D_A / 4 - w` put the camera pointer's
//! load before the division's `bltzl` as in the target: each site alone 1295 -> 1035 (one child each), both 775
//! (the beam's pair pass composes them).
//!
//! One child per relational conjunct of a top-level `&&`/`||` chain (a conjunct with exactly one top-level relational
//! operator and no assignment, `?:` or comma), plus one child per conjunct text that appears at two or more sites
//! with every such site mirrored: the same test often guards several arms and wants the same spelling everywhere.
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::close_of;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "conjunct_relational_mirror",
    families: &["conjunct_relational_mirror"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "conjunct_relational_mirror";
const LIMIT: usize = 160;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The one top-level relational operator of `term`: (start, length, mirrored); `None` when there is none, several, a
/// shift-assign, or a top-level `?`, `,` or assignment.
fn relation(term: &[char]) -> Option<(usize, usize, &'static str)> {
    let mut depth = 0i64;
    let mut found: Option<(usize, usize, &'static str)> = None;
    let mut i = 0;
    while i < term.len() {
        let c = term[i];
        let next = term.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '?' | ',' => return None,
            '-' if next == Some('>') => {
                i += 2;
                continue;
            }
            '<' | '>' => {
                if next == Some(c) {
                    i += 2; // a shift
                    if term.get(i) == Some(&'=') {
                        return None;
                    }
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let eq = next == Some('=');
                let mirrored = match (c, eq) {
                    ('<', false) => ">",
                    ('<', true) => ">=",
                    ('>', false) => "<",
                    _ => "<=",
                };
                found = Some((i, if eq { 2 } else { 1 }, mirrored));
                i += if eq { 2 } else { 1 };
                continue;
            }
            '=' if next != Some('=') && i > 0 && !matches!(term[i - 1], '=' | '!' | '<' | '>') => return None,
            _ => {}
        }
        i += 1;
    }
    found
}

/// The conjuncts of `cond` split at its top-level `&&`/`||`: (start, end) offsets, trimmed of blanks. One entry when
/// the test has no top-level chain.
fn conjuncts(cond: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut depth = 0i64;
    let mut start = 0;
    let mut i = 0;
    while i < cond.len() {
        let c = cond[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' | '|' if depth == 0 && cond.get(i + 1) == Some(&c) => {
                out.push((start, i));
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((start, cond.len()));
    out.into_iter()
        .filter_map(|(a, b)| {
            let mut a = a;
            let mut b = b;
            while a < b && cond[a].is_whitespace() {
                a += 1;
            }
            while b > a && cond[b - 1].is_whitespace() {
                b -= 1;
            }
            (a < b).then_some((a, b))
        })
        .collect()
}

/// The spans of the conjuncts that are no chain themselves: m2c writes `((A && B) && C) && D`, each term in brackets.
fn leaves(cond: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for (mut a, mut b) in conjuncts(cond) {
        let mut stripped = false;
        while cond[a] == '(' && close_of(cond, a) == Some(b - 1) {
            a += 1;
            b -= 1;
            stripped = true;
            while a < b && cond[a].is_whitespace() {
                a += 1;
            }
            while b > a && cond[b - 1].is_whitespace() {
                b -= 1;
            }
            if a == b {
                break;
            }
        }
        if a == b {
            continue;
        }
        if stripped {
            out.extend(leaves(&cond[a..b]).into_iter().map(|(x, y)| (a + x, a + y)));
        } else {
            out.push((a, b));
        }
    }
    out
}

/// A mirrored conjunct: its absolute span in the source, its text, and the replacement.
struct Site {
    start: usize,
    end: usize,
    text: String,
    mirrored: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let test = re(r"\b(?:if|while)\s*\(");
    let mut sites: Vec<Site> = vec![];
    let mut at = part.opening;
    while let Some(m) = test.search(&clean[..part.end], at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(clean, open) else { continue };
        let cond = &clean[open + 1..close];
        let terms = leaves(cond);
        if terms.len() < 2 {
            continue; // a single comparison is relational_operand_mirror's
        }
        for (a, b) in terms {
            let term = &cond[a..b];
            let Some((op, len, mirrored)) = relation(term) else { continue };
            let left = s(&term[..op]);
            let right = s(&term[op + len..]);
            let (l, r) = (left.trim(), right.trim());
            if l.is_empty() || r.is_empty() {
                continue;
            }
            let start = open + 1 + a;
            let end = open + 1 + b;
            let text: String = source[start..end].iter().collect();
            if text.contains('\n') {
                continue; // a conjunct spread over lines is left as written
            }
            sites.push(Site { start, end, text: s(term), mirrored: format!("{r} {mirrored} {l}") });
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |out: &mut Vec<(Text, Text)>, child: Text| {
        if child != source && !out.iter().any(|(_, c)| *c == child) && out.len() < LIMIT {
            out.push((cs(FAMILY), child));
        }
    };
    let mut seen: Vec<&str> = vec![];
    for site in &sites {
        if seen.contains(&site.text.as_str()) {
            continue;
        }
        seen.push(&site.text);
        let same: Vec<&Site> = sites.iter().filter(|x| x.text == site.text).collect();
        if same.len() > 1 {
            let edits: Vec<_> = same.iter().map(|x| (x.start, x.end, cs(&x.mirrored))).collect();
            push(&mut out, edit(source, &edits));
        }
    }
    for site in &sites {
        push(&mut out, edit(source, &[(site.start, site.end, cs(&site.mirrored))]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "conjunct_relational_mirror.variants" => {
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
    fn mirrors_one_conjunct_at_a_time() {
        let src = "void f(void) {\n    if (w < z && D / 4 - w < p->z) {\n        h();\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let kids: Vec<String> = res.iter().map(|(_, c)| s(c)).collect();
        assert!(kids.iter().any(|k| k.contains("if (z > w && D / 4 - w < p->z) {")), "{kids:?}");
        assert!(kids.iter().any(|k| k.contains("if (w < z && p->z > D / 4 - w) {")), "{kids:?}");
    }

    #[test]
    fn looks_inside_bracketed_chains() {
        let src = "void f(void) {\n    if (((x >= (*(p + 0))) && (((*(p + 0)) + 3) >= x)) && (y <= 3)) {\n        h();\n    }\n}\n";
        let kids: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, c)| s(c)).collect();
        assert_eq!(kids.len(), 3, "{kids:?}");
        assert!(kids.iter().any(|k| k.contains("if ((((*(p + 0)) <= x) && (((*(p + 0)) + 3) >= x)) && (y <= 3))")), "{kids:?}");
    }

    #[test]
    fn mirrors_a_repeated_conjunct_everywhere_too() {
        let src = "void f(void) {\n    if (a && D / 4 - w < p->z) {\n        h();\n    }\n    if (b || D / 4 - w < p->z) {\n        g();\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        let kids: Vec<String> = res.iter().map(|(_, c)| s(c)).collect();
        assert_eq!(kids.len(), 3, "{kids:?}");
        assert!(kids[0].contains("if (a && p->z > D / 4 - w)") && kids[0].contains("if (b || p->z > D / 4 - w)"), "{}", kids[0]);
    }

    #[test]
    fn leaves_single_tests_shifts_and_assignments() {
        let src = "void f(void) {\n    if (a < b) {\n        h();\n    }\n    if ((a << 2) && c) {\n        h();\n    }\n    if ((x = y) && a < b < c) {\n        h();\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
