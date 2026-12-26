//! Rust-only repair: the edges several calls of one macro or function take, held in one local per argument position that
//! all the calls share, with the test that guards a call reading them too.
//!
//! ```text
//!                                                  s32 edge_1;
//!                                                  s32 edge_3;
//!                                                  edge_3 = v->top;
//! if (v->top != 0) {                               if (edge_3 != 0) {
//!     FILL(0, 0, 479, v->top - 1);                     FILL(0, 0, 479, edge_3 - 1);
//! }                                                }
//!                                                  edge_1 = v->y + v->h;
//!                                                  edge_3 = 240;
//! if (v->y + v->h != 240) {               ->       if (edge_1 != edge_3) {
//!     FILL(0, v->y + v->h, 479, 239);                  FILL(0, edge_1, 479, edge_3 - 1);
//! }                                                }
//!                                                  edge_1 = v->top;
//!                                                  edge_3 = v->y + v->h;
//! COLOUR(c);                                       COLOUR(c);
//! FILL(0, v->top, 479, v->y + v->h - 1);           FILL(0, edge_1, 479, edge_3 - 1);
//! ```
//!
//! A game that draws several bands reuses two locals for their edges. The target then loads a member once before the test
//! and keeps it over the display-list stores, and the literal it is compared with sits in the register of the other edge,
//! which no expression written in place gives. All calls have to change together: on a Nintendo 64 view-border drawer
//! (KMC GCC 2.7.2 `-O2`) the whole is 6115 -> 0, and every smaller step the library had stopped at 965.
//!
//! An argument position gets a local when two or more of the calls take a computed value there. A constant the calls add
//! or take away alike (`- 1`) stays at the call. A tested literal goes into another position's local when that call's
//! argument is the literal with the same constant (`239` is `240 - 1`). The second child sets the edges of a call without
//! a test directly before it and not before the statement above.
use super::arm_flow_kit::{line_indent, matching, skip_ws, squeeze, units, word_at};
use super::integer_repair_support::{edit, integer, split_args, view, View};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "shared_edge_locals";
const MAX_LOCALS: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

struct Guard {
    start: usize,
    /// what stands on both sides of the comparison
    sides: [(usize, usize); 2],
}

struct Site {
    name: String,
    start: usize,
    /// the statement above, when it is a plain one
    above: Option<usize>,
    args: Vec<(usize, usize)>,
    guard: Option<Guard>,
    /// the statements between the guard's brace and the call
    before: (usize, usize),
}

/// An argument: what it computes and the constant added to it (`v->top - 1`: `v->top` and `-1`).
struct Arg {
    base: (usize, usize),
    added: i128,
    literal: Option<i128>,
}

fn trimmed(clean: &[char], (mut a, mut b): (usize, usize)) -> (usize, usize) {
    while a < b && clean[a].is_whitespace() {
        a += 1;
    }
    while b > a && clean[b - 1].is_whitespace() {
        b -= 1;
    }
    (a, b)
}

fn argument(clean: &[char], at: (usize, usize)) -> Arg {
    let (a, b) = trimmed(clean, at);
    if let Some(value) = integer(&clean[a..b]) {
        return Arg { base: (a, b), added: 0, literal: Some(value) };
    }
    let mut depth = 0i32;
    let mut sign = None;
    for i in a..b {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' if depth == 0 && i > a && !matches!(clean.get(i + 1), Some('>' | '-' | '+')) => sign = Some(i),
            '*' | '/' | '%' | '<' | '>' | '&' | '|' | '^' | '?' if depth == 0 && i > a && clean[i - 1] != '-' => sign = None,
            _ => {}
        }
    }
    if let Some(i) = sign {
        let (_, end) = trimmed(clean, (a, i));
        let (from, to) = trimmed(clean, (i + 1, b));
        if let Some(value) = integer(&clean[from..to]) {
            if end > a && !"+-*/%&|^(<>".contains(clean[end - 1]) {
                return Arg { base: (a, end), added: if clean[i] == '-' { -value } else { value }, literal: None };
            }
        }
    }
    Arg { base: (a, b), added: 0, literal: None }
}

/// A value read from memory, without a call or a write and not a float's.
fn computed(clean: &[char], (a, b): (usize, usize)) -> bool {
    // a member as m2c writes one before the record is typed
    let text = &super::csource::sub_with(&re(r"\bM2C_FIELD\(\w+, [su](?:8|16|32) \*, \w+\)"), &clean[a..b], |_, _| cs("p->m"));
    (re(r"->|\w\.\w|\[").search(text, 0).is_some())
        && re(r"[A-Za-z_]\w*\s*\(|(?<![=!<>])=(?!=)|\+\+|--|\bf(?:32|64)\b|\bfloat\b|\bdouble\b|\d\.|[?,\x22']").search(text, 0).is_none()
}

fn guard(clean: &[char], start: usize) -> Option<(Guard, (usize, usize))> {
    let open = skip_ws(clean, start + 2);
    let close = matching(clean, open)?;
    let brace = skip_ws(clean, close + 1);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let (mut depth, mut found, mut i) = (0i32, vec![], open + 1);
    while i < close {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' | '|' | '?' if depth == 0 => return None,
            '-' if clean[i + 1] == '>' => i += 1,
            '=' | '!' | '<' | '>' if depth == 0 => {
                let long = clean[i + 1] == '=';
                if !long && !"<>".contains(clean[i]) || "<>".contains(clean[i + 1]) {
                    return None;
                }
                found.push((i, i + 1 + long as usize));
                i += long as usize;
            }
            _ => {}
        }
        i += 1;
    }
    let [(a, b)] = found[..] else { return None };
    Some((Guard { start, sides: [trimmed(clean, (open + 1, a)), trimmed(clean, (b, close))] }, (brace, matching(clean, brace)?)))
}

fn sites(clean: &[char], lo: usize, hi: usize, owner: Option<usize>, out: &mut Vec<Site>) -> Option<()> {
    let list = units(clean, lo, hi)?;
    let mut above = None;
    for &(start, end) in &list {
        let word = word_at(clean, start);
        let next = skip_ws(clean, start + word.chars().count());
        match word.as_str() {
            "" | "if" | "for" | "while" | "switch" | "do" => {
                if word == "if" || clean[start] == '{' {
                    // the braced arms: only the first belongs to this test
                    let mut at = start;
                    let mut first = true;
                    while let Some(brace) = (at..end).find(|&i| clean[i] == '{') {
                        let close = matching(clean, brace)?;
                        sites(clean, brace + 1, close, (first && word == "if").then_some(start), out)?;
                        first = false;
                        at = close + 1;
                    }
                }
                above = None;
                continue;
            }
            "return" | "sizeof" => {}
            _ if clean.get(next) == Some(&'(') => {
                let close = matching(clean, next)?;
                if clean.get(skip_ws(clean, close + 1)) == Some(&';') {
                    let args = split_args(&clean[next + 1..close]).into_iter().map(|(a, b)| (next + 1 + a, next + 1 + b)).collect();
                    let guard = owner.and_then(|o| guard(clean, o)).map(|(g, _)| g);
                    out.push(Site { name: word, start, above, args, guard, before: (lo, start) });
                }
            }
            _ => {}
        }
        above = Some(start);
    }
    Some(())
}

fn written(part: &View, group: &[&Site], early: bool) -> Option<Text> {
    let clean = &part.clean;
    let count = group[0].args.len();
    let args: Vec<Vec<Arg>> = group.iter().map(|s| s.args.iter().map(|&a| argument(clean, a)).collect()).collect();
    let roles: Vec<(usize, i128)> = (0..count)
        .filter_map(|p| {
            let held: Vec<&Arg> = args.iter().map(|a| &a[p]).filter(|a| a.literal.is_none() && computed(clean, a.base)).collect();
            (held.len() > 1 && held.iter().all(|a| a.added == held[0].added)).then(|| (p, held[0].added))
        })
        .collect();
    if roles.len() < 2 || roles.len() > MAX_LOCALS {
        return None;
    }
    let local = |p: usize| format!("edge_{p}");
    if roles.iter().any(|r| re(&format!(r"\b{}\b", local(r.0))).search(clean, 0).is_some()) {
        return None;
    }
    let read = |p: usize, added: i128| match added {
        0 => local(p),
        a if a < 0 => format!("{} - {}", local(p), -a),
        a => format!("{} + {a}", local(p)),
    };
    let text = |(a, b): (usize, usize)| part.source[a..b].iter().collect::<String>();
    let mut edits: Vec<Edit> = vec![];
    let mut stage = |at: usize, sets: &[(usize, String)]| {
        let indent: String = line_indent(&part.source, at).into_iter().collect();
        let lines: String = sets.iter().map(|(p, value)| format!("{} = {value};\n{indent}", local(*p))).collect();
        (at, at, cs(&lines))
    };
    for (site, args) in group.iter().zip(&args) {
        let mut pending: Vec<usize> = roles.iter().map(|r| r.0).filter(|&p| args[p].literal.is_none() && computed(clean, args[p].base)).collect();
        if pending.is_empty() {
            continue;
        }
        if let Some(guard) = &site.guard {
            let tested = pending.iter().copied().find_map(|p| {
                let same = |side: (usize, usize)| squeeze(&clean[side.0..side.1]) == squeeze(&clean[args[p].base.0..args[p].base.1]);
                guard.sides.iter().position(|&s| same(s)).map(|side| (p, side))
            });
            // `else if` can't be set up in front, and a write to the member before the call would change what it takes
            let behind_else = re(r"\belse\s*\Z").search(&clean[..guard.start], 0).is_some();
            if let Some((p, side)) = tested.filter(|_| !behind_else) {
                let base = text(args[p].base);
                let assigned = squeeze(&clean[site.before.0..site.before.1]).iter().collect::<String>();
                let key: String = squeeze(&cs(&base)).iter().collect();
                if assigned.contains(&format!("{key}=")) {
                    return None;
                }
                let mut sets = vec![(p, base)];
                edits.push((guard.sides[side].0, guard.sides[side].1, cs(&local(p))));
                let other = guard.sides[1 - side];
                if let Some(value) = integer(&clean[other.0..other.1]).filter(|&v| v != 0) {
                    if let Some(&(q, added)) = roles.iter().find(|&&(q, added)| q != p && args[q].literal == Some(value + added)) {
                        sets.push((q, text(other)));
                        edits.push((other.0, other.1, cs(&local(q))));
                        edits.push((args[q].base.0, args[q].base.1, cs(&read(q, added))));
                    }
                }
                edits.push((args[p].base.0, args[p].base.1, cs(&local(p))));
                edits.push(stage(guard.start, &sets));
                pending.retain(|&q| q != p);
            }
        }
        if !pending.is_empty() {
            let sets: Vec<(usize, String)> = pending.iter().map(|&p| (p, text(args[p].base))).collect();
            edits.extend(pending.iter().map(|&p| (args[p].base.0, args[p].base.1, cs(&local(p)))));
            edits.push(stage(site.above.filter(|_| early).unwrap_or(site.start), &sets));
        }
    }
    let first = skip_ws(clean, part.opening + 1);
    let indent: String = line_indent(&part.source, first).into_iter().collect();
    let kind = if re(r"\bs32\b").search(clean, 0).is_some() { "s32" } else { "int" };
    let declared: String = roles.iter().map(|r| format!("\n{indent}{kind} {};", local(r.0))).collect();
    edits.push((part.opening + 1, part.opening + 1, cs(&declared)));
    Some(edit(&part.source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut found = vec![];
    let Some(end) = matching(&part.clean, part.opening) else { return vec![] };
    if sites(&part.clean, part.opening + 1, end, None, &mut found).is_none() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut done: Vec<(&str, usize)> = vec![];
    for site in &found {
        let key = (site.name.as_str(), site.args.len());
        if key.1 < 2 || done.contains(&key) {
            continue;
        }
        done.push(key);
        let group: Vec<&Site> = found.iter().filter(|s| (s.name.as_str(), s.args.len()) == key).collect();
        for early in [true, false] {
            if let Some(text) = written(&part, &group, early) {
                if !out.iter().any(|(_, t)| *t == text) {
                    out.push((cs(FAMILY), text));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_edge_locals.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const BANDS: &str = "void f(V *v) {\n    if (v->top != 0) {\n        COLOUR(1);\n        FILL(0, 0, 479, v->top - 1);\n    }\n    if (v->y + v->h != 240) {\n        FILL(0, v->y + v->h, 479, 239);\n    }\n    COLOUR(v->c);\n    FILL(0, v->top, 479, v->y + v->h - 1);\n}\n";

    #[test]
    fn holds_the_edges_and_the_tested_literal_in_shared_locals() {
        let found = texts(BANDS);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0],
            "void f(V *v) {\n    int edge_1;\n    int edge_3;\n    edge_3 = v->top;\n    if (edge_3 != 0) {\n        COLOUR(1);\n        FILL(0, 0, 479, edge_3 - 1);\n    }\n    edge_1 = v->y + v->h;\n    edge_3 = 240;\n    if (edge_1 != edge_3) {\n        FILL(0, edge_1, 479, edge_3 - 1);\n    }\n    edge_1 = v->top;\n    edge_3 = v->y + v->h;\n    COLOUR(v->c);\n    FILL(0, edge_1, 479, edge_3 - 1);\n}\n"
        );
        assert!(found[1].contains("COLOUR(v->c);\n    edge_1 = v->top;\n    edge_3 = v->y + v->h;\n    FILL("));
    }

    #[test]
    fn a_field_read_through_a_macro_is_a_member() {
        let fields = BANDS.replace("v->top", "M2C_FIELD(v, s32 *, 0x50)").replace("v->y", "M2C_FIELD(v, s32 *, 0x48)");
        let found = texts(&fields);
        assert!(found[0].contains("edge_3 = M2C_FIELD(v, s32 *, 0x50);\n    if (edge_3 != 0) {"), "{}", found[0]);
        assert!(texts(&fields.replace("s32 *", "f32 *")).is_empty());
    }

    #[test]
    fn leaves_one_computed_position_a_call_and_a_member_written_before_the_call() {
        assert!(texts("void f(V *v) {\n    FILL(0, v->a, 1, 2);\n    FILL(0, v->b, 1, 2);\n}\n").is_empty());
        assert!(texts("void f(V *v) {\n    FILL(0, g(v->a), 1, h(v->b));\n    FILL(0, g(v->c), 1, h(v->d));\n}\n").is_empty());
        assert!(texts(&BANDS.replace("COLOUR(1);", "v->top = 3;")).is_empty());
    }
}
