//! A store to a write-only member of a local struct written just after an early exit (`if (t) goto done;
//! loc.cur = cur;`), moved above the exit (`loc.cur = cur; if (t) goto done;`).
//!
//! Found on a list-unlink loop built by KMC GCC 2.7.2 (`-G0 -mips3 -O2`, 34 instructions): the target stores the
//! loop's cursor to a stack slot in the exit branch's delay slot, so the store runs on both paths; the saved best wrote
//! it after the exit and the store landed on the fall-through only (two rows reordered, 60). Moved above the guard it
//! was exact (60 -> 0). GCC 2.7.2 never deletes stores to a local aggregate, so such a slot's store survives where the
//! game wrote it, and reorg only fills the branch slot from above. `exit_guard_assign_hoist` moves plain locals only, and
//! `statement_slide` does not cross a `goto`. The move is faithful only when nothing reads the member: every mention of
//! `loc.f` must be an assignment to it, and the struct's address is never taken.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "exit_guard_slot_store_hoist",
    families: &["exit_guard_slot_store_hoist"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "exit_guard_slot_store_hoist";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_][A-Za-z0-9_]*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// No call, assignment, increment or decrement: evaluating it twice or earlier changes nothing.
fn pure(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    if s.contains("++") || s.contains("--") {
        return false;
    }
    if re(&format!(r"{IDENT}\s*\(")).search(t, 0).is_some_and(|m| {
        // A cast like `(s32)` is not a call: the name must not be a type keyword in parentheses.
        let name: String = t[m[0].unwrap()..m[1].unwrap()].iter().collect();
        !matches!(name.trim_end_matches(['(', ' ', '\t', '\n']), "sizeof")
    }) {
        return false;
    }
    let bare: String = s.replace("==", "").replace("!=", "").replace("<=", "").replace(">=", "");
    !bare.contains('=')
}

/// Every mention of `base.member` in the body is the left side of a plain assignment, and `base` is never used bare
/// (address taken, copied, passed).
fn write_only(body: &[char], base: &[char], member: &[char]) -> bool {
    let field = re(&format!(r"\b{}\s*\.\s*{}\b(\s*=(?!=))?", esc(base), esc(member)));
    let hits = finditer(&field, body, 0, body.len());
    if hits.is_empty() || hits.iter().any(|h| h[2].is_none()) {
        return false;
    }
    let bare = re(&format!(r"\b{}\b(?!\s*\.)", esc(base)));
    finditer(&bare, body, 0, body.len()).iter().all(|h| {
        // Its declaration (`} loc;` or `T loc;`) is the only bare mention allowed.
        let after: String = body[h[1].unwrap()..].iter().take_while(|c| c.is_whitespace() || **c == ';').collect();
        after.trim_start().starts_with(';')
            && !body[..h[0].unwrap()].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| *c == '&' || *c == '=' || *c == ',' || *c == '(')
    })
}

/// `variants(source, name)`: each qualifying store moved above its guard, all of them together first.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let guard = re(&format!(
        r"(?<=[;{{}}])(\s*)(if\s*\(([^{{}};]*)\)\s*(?:\{{\s*)?(?:goto\s+{IDENT}|return\b[^;{{}}]*)\s*;(?:\s*\}})?)(\s*)(({IDENT})\s*\.\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);)"
    ));
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1);
    let body = &clean[body_start..body_end];
    let mut sites: Vec<(usize, usize, usize, usize)> = vec![];
    for hit in finditer(&guard, clean, part.opening, part.end) {
        let g = |k: usize| (hit[2 * k].unwrap(), hit[2 * k + 1].unwrap());
        let (gstart, gend) = g(2);
        let (sstart, send) = g(5);
        let test = &clean[g(3).0..g(3).1];
        let base = &clean[g(6).0..g(6).1];
        let member = &clean[g(7).0..g(7).1];
        let rhs = &clean[g(8).0..g(8).1];
        let opens = clean[gstart..gend].iter().filter(|c| **c == '{').count();
        let closes = clean[gstart..gend].iter().filter(|c| **c == '}').count();
        if opens != closes || !pure(test) || !pure(rhs) {
            continue;
        }
        let mention = re(&format!(r"\b{}\s*\.\s*{}\b", esc(base), esc(member)));
        if mention.search(test, 0).is_some() || mention.search(rhs, 0).is_some() || !write_only(body, base, member) {
            continue;
        }
        sites.push((gstart, gend, sstart, send));
    }
    let build = |chosen: &[(usize, usize, usize, usize)]| -> Text {
        let edits: Vec<_> = chosen
            .iter()
            .map(|&(gstart, gend, sstart, send)| {
                let line = source[..gstart].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let indent = &source[line..gstart];
                let mut r = source[sstart..send].to_vec();
                if indent.iter().all(|c| c.is_whitespace()) {
                    r.push('\n');
                    r.extend_from_slice(indent);
                } else {
                    r.push(' ');
                }
                r.extend_from_slice(&source[gstart..gend]);
                (gstart, send, r)
            })
            .collect();
        edit(source, &edits)
    };
    let mut groups: Vec<Vec<_>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.clone());
    }
    groups.extend(sites.iter().map(|s| vec![*s]));
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        let entry = (cs(FAMILY), build(&chosen));
        if entry.1 != source && !out.contains(&entry) {
            out.push(entry);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_guard_slot_store_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"void func_80022EF0(void *arg0, s32 arg1) {
    struct { void *cur; void *pad; void *head; } loc;
    void *head;
    void *cur;

    head = (char *)arg0 + 8;
loop:
    cur = *(void **)((char *)arg0 + 8);
    loc.head = head;
    if (cur == loc.head) goto done;
    loc.cur = cur;
    **(void ***)((char *)cur + 4) = *(void **)cur;
    goto loop;
done:
    func_80016604(D_800827A4);
}
"#;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80022EF0")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_the_slot_store_above_the_exit() {
        let out = run(SAVED);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    loc.head = head;\n    loc.cur = cur;\n    if (cur == loc.head) goto done;\n    **(void"), "{}", out[0]);
    }

    #[test]
    fn braced_exit_and_return() {
        let src = SAVED.replace("if (cur == loc.head) goto done;", "if (cur == loc.head) {\n        return;\n    }");
        let out = run(&src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("loc.cur = cur;\n    if (cur == loc.head) {"), "{}", out[0]);
    }

    #[test]
    fn leaves_a_member_that_is_read() {
        assert!(run(&SAVED.replace("func_80016604(D_800827A4);", "func_80016604(loc.cur);")).is_empty());
        assert!(run(&SAVED.replace("func_80016604(D_800827A4);", "func_80016604(&loc);")).is_empty());
    }

    #[test]
    fn leaves_a_guard_or_value_with_effects() {
        assert!(run(&SAVED.replace("loc.cur = cur;", "loc.cur = next(cur);")).is_empty());
        assert!(run(&SAVED.replace("if (cur == loc.head)", "if ((cur = cur + 1) == loc.head)")).is_empty());
        assert!(run(&SAVED.replace("if (cur == loc.head)", "if (loc.cur == loc.head)")).is_empty());
    }

    #[test]
    fn plain_locals_are_not_this_family() {
        assert!(run(&SAVED.replace("loc.cur = cur;", "head = cur;")).is_empty());
    }
}
