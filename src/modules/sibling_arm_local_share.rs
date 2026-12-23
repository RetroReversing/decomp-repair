//! Rust-only repair: the integer local each arm of one `if`/`else` declares for itself, written as one local of the
//! function that both arms set.
//!
//! ```text
//! if (s->step > 0) {                      u16 add;
//!     int add = (u16)s->step;             if (s->step > 0) {
//!     .. add ..                               add = (u16)s->step;
//! } else {                          ->        .. add ..
//!     u16 dec = -s->step;                 } else {
//!     .. dec ..                               add = -s->step;
//! }                                           .. add ..
//!                                         }
//! ```
//!
//! One local set in both arms is one pseudo with two sets, which global.c allocates; a local of each arm lives in one
//! block and local-alloc gives it the first free register. A GBA step function (old_agbcc -mthumb-interwork -O2) loaded the
//! step and the level in each other's registers in both arms: 50 -> 10, and either arm's local alone moved nothing.
//! `sibling_block_role_share` pairs locals of one type set from the same expression, two pairs at a time.
//!
//! Same program: only one arm runs, neither local is named outside its arm and nothing takes an address. Locals of two types share
//! the narrower one only when the wider is an `int` whose one value is cast to it (`int add = (u16)..`), so it
//! holds the same number and promotes to the same type.
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{close, finditer, group, re, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_arm_local_share",
    families: &["sibling_arm_local_share"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_arm_local_share";
const LIMIT: usize = 8;

struct Local {
    kind: String,
    name: String,
    value: Option<String>,
    /// The declaration, from its type to after its `;`.
    at: (usize, usize),
    /// Another declaration follows it, so nothing can be assigned in its place.
    followed: bool,
}

/// Where `name` is mentioned in `clean[from..to]`, not as a member.
fn mentions(clean: &[char], from: usize, to: usize, name: &str) -> Vec<usize> {
    finditer(&re(&format!(r"(?<![\w.])(?<!->){name}\b")), clean, from, to).iter().map(|m| m[0].unwrap()).collect()
}

/// The declarations at the head of the block that opens at `open`; the single-name integer ones are returned.
fn head(clean: &[char], open: usize, end: usize) -> Vec<Local> {
    let any = re(&format!(
        r"\s*(?!(?:return|goto|else|case|do|break|continue)\b)(?:(?:const|volatile|struct|union|unsigned|signed|register|static|long|short)\s+)*[A-Za-z_]\w*(?:\s+|\s*\*[\s*]*){IDENT}\s*(?:\[[^\];]*\]\s*)*(?:[,=][^;]*)?;"
    ));
    let one = re(&format!(r"\s*(({INTEGER})\s+({IDENT})\s*(?:=\s*([^;,{{}}]+))?;)"));
    let mut out: Vec<Local> = vec![];
    let mut at = open + 1;
    while let Some(m) = any.match_at(&clean[..end], at) {
        if let Some(last) = out.last_mut() {
            last.followed = true;
        }
        if let Some(d) = one.match_at(&clean[..end], at).filter(|d| d[1] == m[1]) {
            let text = |n: usize| group(clean, &d, n).iter().collect::<String>().trim().to_string();
            out.push(Local {
                kind: text(2).split_whitespace().collect::<Vec<_>>().join(" "),
                name: text(3),
                value: d[8].map(|_| text(4)),
                at: (d[2].unwrap(), d[3].unwrap()),
                followed: false,
            });
        }
        at = m[1].unwrap();
    }
    out
}

/// Whether `value` is one operand cast to `kind`: `(u16)s->step`, `(u16)-s->step`.
fn cast_to(value: &str, kind: &str) -> bool {
    re(&format!(r"\(\s*{kind}\s*\)\s*-?\s*(?:{IDENT}(?:(?:->|\.){IDENT})*|\([^()]*\))\Z")).match_at(&cs(value), 0).is_some()
}

/// The type both locals can have.
fn shared(clean: &[char], a: &Local, a_arm: (usize, usize), b: &Local, b_arm: (usize, usize)) -> Option<String> {
    if a.kind == b.kind {
        return Some(a.kind.clone());
    }
    let narrow = |t: &str| ["u8", "s8", "u16", "s16"].contains(&t);
    let holds = |wide: &Local, arm: (usize, usize), kind: &str| {
        let written = re(&format!(
            r"(?<![\w.])(?<!->){0}\s*(?:=(?!=)|\+\+|--|(?:[+\-*/%&|^]|<<|>>)=)|(?:\+\+|--)\s*\(?\s*{0}\b", wide.name
        ));
        ["int", "s32"].contains(&wide.kind.as_str())
            && wide.value.as_deref().is_some_and(|v| cast_to(v, kind))
            && finditer(&written, clean, wide.at.1, arm.1).is_empty()
    };
    if narrow(&b.kind) && holds(a, a_arm, &b.kind) {
        return Some(b.kind.clone());
    }
    (narrow(&a.kind) && holds(b, b_arm, &a.kind)).then(|| a.kind.clone())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (top, bottom) = (part.opening + 1, part.end.saturating_sub(1));
    let (test, then, other) = (re(r"\bif\s*\("), re(r"\s*\{"), re(r"\s*else\s*\{"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&test, clean, top, bottom) {
        let arms = || {
            let shut = close(clean, hit[1].unwrap() - 1, '(', ')')?;
            let a = then.match_at(clean, shut)?[1].unwrap() - 1;
            let a_end = close(clean, a, '{', '}')?;
            let b = other.match_at(clean, a_end)?[1].unwrap() - 1;
            Some(((a, a_end), (b, close(clean, b, '{', '}')?)))
        };
        let Some((a_arm, b_arm)) = arms() else { continue };
        let (firsts, seconds) = (head(clean, a_arm.0, a_arm.1), head(clean, b_arm.0, b_arm.1));
        for a in &firsts {
            for b in &seconds {
                let Some(kind) = shared(clean, a, a_arm, b, b_arm) else { continue };
                if [a, b].iter().any(|l| l.followed && l.value.is_some()) {
                    continue;
                }
                let own = |l: &Local, arm: (usize, usize)| {
                    let body = slice(clean, arm.0, arm.1);
                    let again = re(&format!(r"(?:{INTEGER}|\*|[A-Za-z_]\w*(?<!return)(?<!else)(?<!goto)(?<!case))\s+\**{}\s*[;,=\[]", l.name));
                    !address_taken(body, &cs(&l.name)) && again.find_all(body).len() == 1
                };
                if !own(a, a_arm) || !own(b, b_arm) {
                    continue;
                }
                let inside = |at: usize, arm: (usize, usize)| arm.0 < at && at < arm.1;
                // The shared name is one arm's, named nowhere else; the parameters count too.
                let free = |l: &Local| {
                    mentions(clean, top, bottom, &l.name)
                        .iter()
                        .all(|&at| (l.name == a.name && inside(at, a_arm)) || (l.name == b.name && inside(at, b_arm)))
                        && !re(&format!(r"\b{}\b", l.name)).search(slice(clean, part.opening.saturating_sub(400), part.opening), 0)
                            .is_some_and(|m| !slice(clean, part.opening.saturating_sub(400) + m[0].unwrap(), part.opening).contains(&';'))
                };
                let Some(kept) = [a, b].into_iter().find(|l| free(l)).map(|l| l.name.clone()) else { continue };
                let mut edits: Vec<Edit> = vec![(top, top, cs(&format!("\n    {kind} {kept};")))];
                for (l, arm) in [(a, a_arm), (b, b_arm)] {
                    let set = l.value.as_ref().map(|_| {
                        let from = l.at.0 + slice(clean, l.at.0, l.at.1).iter().position(|&c| c == '=').unwrap();
                        format!("{kept} {}", slice(source, from, l.at.1).iter().collect::<String>())
                    });
                    edits.push((l.at.0, l.at.1, cs(&set.unwrap_or_default())));
                    if l.name != kept {
                        for at in mentions(clean, l.at.1, arm.1, &l.name) {
                            edits.push((at, at + l.name.chars().count(), cs(&kept)));
                        }
                    }
                }
                let child = edit(source, &edits);
                if !out.iter().any(|(_, c)| *c == child) {
                    out.push((cs(FAMILY), child));
                }
                if out.len() == LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_arm_local_share.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const ARMS: &str = "s32 f(Slot *s) {\n    s32 done;\n    if (s->step > 0) {\n        int add = (u16)s->step;\n        s->level = add + s->level;\n    } else {\n        u16 dec = -s->step;\n        if (s->level > dec) { dec = s->level - dec; s->level = dec; }\n    }\n    return done;\n}\n";

    #[test]
    fn the_arms_locals_become_one_of_the_narrow_type() {
        assert_eq!(run(ARMS), vec!["s32 f(Slot *s) {\n    u16 add;\n    s32 done;\n    if (s->step > 0) {\n        add = (u16)s->step;\n        s->level = add + s->level;\n    } else {\n        add = -s->step;\n        if (s->level > add) { add = s->level - add; s->level = add; }\n    }\n    return done;\n}\n"]);
    }

    #[test]
    fn a_wider_local_that_may_not_fit_is_left() {
        assert!(run(&ARMS.replace("(u16)s->step", "s->step")).is_empty());
        assert!(run(&ARMS.replace("(u16)s->step", "(u16)s->step + 1")).is_empty());
        assert!(run(&ARMS.replace("int add", "u32 add")).is_empty());
        assert!(run(&ARMS.replace("s->level = add + s->level;", "add += 5; s->level = add;")).is_empty());
    }

    #[test]
    fn one_type_needs_no_cast_and_a_name_used_elsewhere_gives_way() {
        let src = "void f(s32 add) {\n    if (g(add)) {\n        s32 x;\n        x = 1;\n        g(x);\n    } else {\n        s32 add = 2;\n        g(add);\n    }\n}\n";
        assert_eq!(run(src), vec!["void f(s32 add) {\n    s32 x;\n    if (g(add)) {\n        \n        x = 1;\n        g(x);\n    } else {\n        x = 2;\n        g(x);\n    }\n}\n"]);
    }

    #[test]
    fn an_address_an_else_if_and_a_later_declaration_are_left() {
        assert!(run(&ARMS.replace("s->level = dec;", "h(&dec);")).is_empty());
        assert!(run(&ARMS.replace("} else {\n        u16", "} else if (g()) {\n        u16")).is_empty());
        assert!(run(&ARMS.replace("(u16)s->step;", "(u16)s->step;\n        s32 y = add;")).is_empty());
    }
}
