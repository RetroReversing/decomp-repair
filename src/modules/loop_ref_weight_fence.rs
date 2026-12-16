//! loop_ref_weight_fence: an assignment inside a loop wrapped in a one-shot `do { .. } while (0);`, alone or together
//! with the other assignments to the same variable, so the variables it reads and writes count for more when the
//! register allocator ranks them.
//!
//! flow.c counts each reference of a pseudo weighted by the loop depth of the insn, and a `do { } while (0)` opens a
//! loop of its own (its NOTE_INSN_LOOP_BEG raises the depth), while global.c allocates pseudos in the order of
//! `floor_log2(refs) * refs / live_length`. Wrapping a statement raises the priority of exactly the pseudos it
//! mentions, without moving an instruction. On a 775-instruction results-menu drawer (SN64 GCC 2.7.2, `-G0 -mips3 -O1`)
//! a narrowed parameter, its `- 8` and a `0x1000` constant were all invariants of the outer loop and came out in each
//! other's registers; wrapping the two uses of the derived values (both assignments to one temporary) put them in the
//! target's order (65 -> 40), and wrapping the inner counter's increment put it above the slot tier it was tied with
//! (with that tier split from an unrelated variable, 40 -> 10). The fence is scaffolding (it changes no behaviour);
//! the counts are from the passes.py allocation table.
//!
//! Children: local assignment groups and individual assignments, followed by narrow scaled field-store candidates
//! and groups of RGB565 decodes at the start of a shared shade-scaling phase. The red companion is offered
//! once the blue decodes already have one-shot scopes. It also groups staged
//! fixed-point shade products for the complete quads in a shared switch.
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::jutil::{named, named_span};
use super::pattern_repairs::{contains, finditer, re_m, Edit};
use super::reuse_disjoint_color_scalar::{arm_at, switch_arms, Scope};
use super::{cs, csource, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "loop_ref_weight_fence";
const LIMIT: usize = 32;
const FIELD_STORE_LIMIT: usize = 4;
const SHADE_GROUP_LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 175,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SKIP: &[&str] = &[
    "if", "else", "while", "for", "do", "return", "goto", "switch", "case", "default", "break", "continue", "s8", "u8",
    "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "unsigned", "signed", "float",
    "double", "void", "struct", "union", "const", "volatile", "register", "static",
];

fn ok(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn close(b: &[u8], at: usize, open: u8, shut: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn word_at(b: &[u8], at: usize, w: &str) -> bool {
    let wb = w.as_bytes();
    b.len() >= at + wb.len()
        && &b[at..at + wb.len()] == wb
        && (at == 0 || !ok(b[at - 1]))
        && !b.get(at + wb.len()).is_some_and(|&c| ok(c))
}

/// The bodies (`{` .. just past `}`) of the real loops in `b[from..to]`.
fn loop_bodies(b: &[u8], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for i in from..to {
        let body = if word_at(b, i, "do") {
            Some(skip_ws(b, i + 2))
        } else if word_at(b, i, "while") || word_at(b, i, "for") {
            let p = skip_ws(b, i + if b[i] == b'w' { 5 } else { 3 });
            if b.get(p) != Some(&b'(') {
                None
            } else {
                close(b, p, b'(', b')').map(|q| skip_ws(b, q))
            }
        } else {
            None
        };
        if let Some(open) = body {
            if b.get(open) == Some(&b'{') {
                if let Some(end) = close(b, open, b'{', b'}') {
                    // a one-shot `do { } while (0)` is a fence, not a loop to search
                    let w = skip_ws(b, end);
                    let zero = word_at(b, i, "do") && b[w..].starts_with(b"while (0)");
                    if !zero {
                        out.push((open, end));
                    }
                }
            }
        }
    }
    out
}

/// A computed record-bound store can carry the narrowed count across intervening calls.
fn scaled_field_store(stmt: &str) -> bool {
    if !stmt.starts_with("M2C_FIELD(") {
        return false;
    }
    let Some(end) = close(stmt.as_bytes(), "M2C_FIELD".len(), b'(', b')') else { return false };
    let Some(rhs) = stmt[end..].trim_start().strip_prefix('=') else { return false };
    !rhs.starts_with('=') && !rhs.contains(['{', '}', '?']) && rhs.contains("<<") && rhs.contains('+')
}

/// The assignments in `b[open+1..end-1]`: (start, end past `;`, assigned name).
/// A field store has an empty name because only scalar locals participate in groups.
fn assignments(b: &[u8], open: usize, end: usize) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    let mut i = open + 1;
    let mut start = i;
    let mut paren = 0;
    while i < end - 1 {
        match b[i] {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'{' | b'}' if paren == 0 => start = i + 1,
            b':' if paren == 0 => start = i + 1,
            b';' if paren == 0 => {
                let s = skip_ws(b, start);
                let stmt = std::str::from_utf8(&b[s..i]).unwrap_or("");
                let first: String = stmt.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let lhs_end = first.len();
                let rest = stmt[lhs_end..].trim_start();
                let assigns = ["=", "+=", "-=", "|=", "&=", "^=", "<<=", ">>="].iter().any(|op| {
                    rest.starts_with(op) && !rest.starts_with("==")
                });
                if !first.is_empty()
                    && !first.as_bytes()[0].is_ascii_digit()
                    && !SKIP.contains(&first.as_str())
                    && assigns
                    && !stmt.contains(['{', '}'])
                    && !stmt.contains('?')
                {
                    out.push((s, i + 1, first));
                } else if first == "M2C_FIELD" && scaled_field_store(stmt) {
                    out.push((s, i + 1, String::new()));
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Weight a common channel in arms that start scaling immediately after the RGB565 triple.
fn shade_groups(source: &[char], name: &[char], loops: &[(usize, usize)]) -> Vec<Vec<char>> {
    if !contains(source, " & 0x1F) * 8;") || !contains(source, " != 0x1000)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(arms) = switch_arms(clean, part.opening, part.end) else { return vec![] };
    let locals = locals_for(&part);
    let is_local = |value: &[char], before: usize, types: &[&str]| {
        locals.iter().any(|local| local.end <= before && local.name(&part) == value
            && types.iter().any(|ty| local.type_(&part) == cs(ty)))
    };
    let blue = re_m(&format!(
        concat!(
            r"^[ \t]*{id} = \(u32\) \((?P<word>{id}) & 0xF800\) >> 8;\r?\n",
            r"[ \t]*{id} = \(u16\) \(\(u32\) \((?P=word) & 0x7E0\) >> 3\);\r?\n",
            r"(?P<indent>[ \t]*)(?P<statement>(?P<target>{id}) = \((?P=word) & 0x1F\) \* 8;)",
            r"(?P<newline>\r?\n)[ \t]*if \((?P<scale>{id}) != 0x1000\) \{{"
        ),
        id = IDENT,
    ));
    let red = re_m(&format!(
        concat!(
            r"^(?P<indent>[ \t]*)(?P<statement>(?P<target>{id}) = \(u32\) \((?P<word>{id}) & 0xF800\) >> 8;)",
            r"(?P<newline>\r?\n)[ \t]*{id} = \(u16\) \(\(u32\) \((?P=word) & 0x7E0\) >> 3\);\r?\n",
            r"[ \t]*do \{{\r?\n[ \t]*{id} = \((?P=word) & 0x1F\) \* 8;\r?\n[ \t]*\}} while \(0\);\r?\n",
            r"[ \t]*if \((?P<scale>{id}) != 0x1000\) \{{"
        ),
        id = IDENT,
    ));
    let mut groups = BTreeMap::<(usize, Vec<char>, Vec<char>), Vec<(Scope, Edit)>>::new();
    for (decode, target_types) in [(&blue, &["s16", "u16"][..]), (&red, &["s16", "u16", "u32"][..])] {
        for hit in finditer(decode, clean, part.opening, part.end) {
            let capture = |name| named(decode, clean, &hit, name).unwrap();
            let lo = named_span(decode, &hit, "indent").unwrap().0;
            let hi = named_span(decode, &hit, "newline").unwrap().1;
            let Some(arm) = arm_at(&arms, lo) else { continue };
            let target = capture("target");
            let scale = capture("scale");
            if !loops.iter().any(|&(open, end)| open < lo && hi < end)
                || source[lo..hi] != clean[lo..hi]
                || !is_local(capture("word"), lo, &["u16"])
                || !is_local(target, lo, target_types)
                || !is_local(scale, lo, &["s32", "u32"])
                || address_taken(part.body(), target)
            {
                continue;
            }
            let indent = capture("indent");
            let statement = capture("statement");
            let newline = capture("newline");
            let change = [indent, &cs("do {"), newline, indent, statement, newline,
                indent, &cs("} while (0);"), newline].concat();
            groups.entry((arm.2, target.to_vec(), scale.to_vec())).or_default().push((arm, (lo, hi, change)));
        }
    }
    groups.into_values().filter_map(|sites| {
        let arms: BTreeSet<_> = sites.iter().map(|(arm, _)| arm.0).collect();
        (arms.len() >= 2 && arms.len() == sites.len()).then(|| {
            edit(source, &sites.into_iter().map(|(_, edit)| edit).collect::<Vec<_>>())
        })
    }).take(SHADE_GROUP_LIMIT).collect()
}

/// Weight a shared scale's products across quad arms, allowing one channel to be outlined.
fn quad_shade_scale_groups(source: &[char], name: &[char], loops: &[(usize, usize)]) -> Vec<Vec<char>> {
    if !contains(source, " != 0x1000)") || !contains(source, ") / 4096;") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(arms) = switch_arms(clean, part.opening, part.end) else { return vec![] };
    let text: String = clean.iter().collect();
    let guard = re_m(&format!(r"^[ \t]*if \((?P<scale>{IDENT}) != 0x1000\) (?P<brace>\{{)"));
    let product = re_m(&format!(
        concat!(
            r"^(?P<indent>[ \t]*)(?P<statement>(?P<temp>{id}) = \(s32\) \((?:\(s16\) )?",
            r"(?P<channel>{id}) \* (?P<scale>{id})\) / 4096;)(?P<newline>\r?\n)",
            r"[ \t]*{id} = (?:(?:\(u16\)|\(s16\)|\(u32\)) (?P=temp);|",
            r"\(\(s16\) (?P=temp) >= 0x100\) \? 0xFF : \(u16\) (?P=temp);)"
        ),
        id = IDENT,
    ));
    let mut groups = BTreeMap::<(usize, Vec<char>), Vec<(Scope, Vec<Edit>)>>::new();
    for hit in finditer(&guard, clean, part.opening, part.end) {
        let open = named_span(&guard, &hit, "brace").unwrap().0;
        let Some(end) = close(text.as_bytes(), open, b'{', b'}') else { continue };
        let Some(arm) = arm_at(&arms, open) else { continue };
        if end > arm.1 || !loops.iter().any(|&(lo, hi)| lo < open && end < hi)
            || contains(&clean[open..end], "while (0)")
        {
            continue;
        }
        let scale = named(&guard, clean, &hit, "scale").unwrap();
        let mut changes = Vec::new();
        let mut channels = BTreeSet::new();
        for calc in finditer(&product, clean, open + 1, end - 1) {
            let capture = |name| named(&product, clean, &calc, name).unwrap();
            let lo = named_span(&product, &calc, "indent").unwrap().0;
            let hi = named_span(&product, &calc, "newline").unwrap().1;
            if capture("scale") != scale || source[lo..hi] != clean[lo..hi] {
                continue;
            }
            channels.insert(capture("channel"));
            let indent = capture("indent");
            let statement = capture("statement");
            let newline = capture("newline");
            changes.push((lo, hi, [indent, &cs("do {"), newline, indent, statement, newline,
                indent, &cs("} while (0);"), newline].concat()));
        }
        // Four RGB triplets, with at most one output handled by an existing helper.
        if (11..=12).contains(&changes.len()) && changes.len() == channels.len() {
            groups.entry((arm.2, scale.to_vec())).or_default().push((arm, changes));
        }
    }
    groups.into_values().filter_map(|sites| {
        let arms: BTreeSet<_> = sites.iter().map(|(arm, _)| arm.0).collect();
        (arms.len() >= 2 && arms.len() == sites.len()).then(|| {
            edit(source, &sites.into_iter().flat_map(|(_, changes)| changes).collect::<Vec<_>>())
        })
    }).take(SHADE_GROUP_LIMIT).collect()
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !text.is_ascii() {
        return out;
    }
    let b = text.as_bytes();
    let Some(head) = text.find(&format!("{name}(")) else { return out };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return out };
    let Some(end) = close(b, open, b'{', b'}') else { return out };
    let loops = loop_bodies(b, open, end);
    let mut seen: Vec<(usize, usize, String)> = vec![];
    for &(lo, le) in &loops {
        for a in assignments(b, lo, le) {
            if !seen.iter().any(|s| s.0 == a.0) {
                seen.push(a);
            }
        }
    }
    seen.sort();
    let wrap = |spans: &[(usize, usize)]| -> String {
        let mut t = text.clone();
        let mut spans = spans.to_vec();
        spans.sort();
        for &(s, e) in spans.iter().rev() {
            let inner = t[s..e].to_string();
            t.replace_range(s..e, &format!("do {{ {inner} }} while (0);"));
        }
        t
    };
    let push = |t: String, out: &mut Vec<(Vec<char>, Vec<char>)>, limit: usize| {
        let item = (cs(FAMILY), cs(&t));
        if !out.contains(&item) && out.len() < limit {
            out.push(item);
        }
    };
    // sets of assignments to one variable first (fewer, and the ones that paid off together)
    let mut names: Vec<&String> = vec![];
    for s in seen.iter().filter(|s| !s.2.is_empty()) {
        if !names.contains(&&s.2) {
            names.push(&s.2);
        }
    }
    for n in names {
        let spans: Vec<(usize, usize)> = seen.iter().filter(|s| &s.2 == n).map(|s| (s.0, s.1)).collect();
        if spans.len() >= 2 {
            push(wrap(&spans), &mut out, LIMIT);
        }
    }
    for s in seen.iter().filter(|s| !s.2.is_empty()) {
        push(wrap(&[(s.0, s.1)]), &mut out, LIMIT);
    }
    if seen.iter().any(|s| s.2.is_empty()) {
        let code: String = csource::blank(source).into_iter().collect();
        let limit = out.len() + FIELD_STORE_LIMIT;
        for s in seen.iter().filter(|s| s.2.is_empty()) {
            if scaled_field_store(&code[s.0..s.1 - 1]) {
                push(wrap(&[(s.0, s.1)]), &mut out, limit);
            }
            if out.len() == limit {
                break;
            }
        }
    }
    out.extend(shade_groups(source, &cs(&name), &loops).into_iter().map(|child| (cs(FAMILY), child)));
    out.extend(quad_shade_scale_groups(source, &cs(&name), &loops).into_iter().map(|child| (cs(FAMILY), child)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_ref_weight_fence.variants" => {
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

    #[test]
    fn wraps_loop_assignments_alone_and_by_variable() {
        let src = "void f(void)\n{\n  i = 0;\n  do\n  {\n    t = a + s;\n    g(t);\n    if (c) {\n      t = s + b; u = t + 8;\n    }\n    i += 1;\n  }\n  while (i < n);\n  t = 0;\n}\n";
        let out = run(src);
        assert!(out[0].contains("do { t = a + s; } while (0);") && out[0].contains("do { t = s + b; } while (0); u = t + 8;"), "{}", out[0]);
        assert!(out.iter().any(|c| c.contains("do { i += 1; } while (0);") && !c.contains("do { t =")), "{out:#?}");
        assert!(out.iter().all(|c| !c.contains("do { i = 0; }") && !c.contains("do { t = 0; }")), "{out:#?}");
        assert_eq!(out.len(), 5, "{out:#?}");
    }

    #[test]
    fn leaves_one_shot_fences_and_code_outside_loops_alone() {
        assert!(run("void f(void)\n{\n  t = 1;\n  do\n  {\n    t = 2;\n  }\n  while (0);\n}\n").is_empty());
        assert!(run("void f(void)\n{\n  while (i < n) {\n    g(i);\n    if (x == 1) h();\n  }\n}\n").is_empty());
    }

    #[test]
    fn weights_the_blue_decodes_before_scaling_in_two_arms() {
        let src = concat!(
            "void f(void) {\ns16 blue;\nu16 red;\nu16 first;\nu16 second;\ns32 scale;\n",
            "do {\nswitch (mode) {\ncase 1:\n{\n",
            "red = (u32) (first & 0xF800) >> 8;\n",
            "green = (u16) ((u32) (first & 0x7E0) >> 3);\n",
            "blue = (first & 0x1F) * 8;\nif (scale != 0x1000) {\nblue = adjust(blue);\n}\n",
            "publish(blue);\n}\nbreak;\ncase 2:\n{\n",
            "red = (u32) (second & 0xF800) >> 8;\n",
            "green = (u16) ((u32) (second & 0x7E0) >> 3);\n",
            "blue = (second & 0x1F) * 8;\nif (scale != 0x1000) {\nblue = adjust(blue);\n}\n",
            "publish(blue);\n}\nbreak;\n}\n} while (keep_going);\n}\n",
        );
        let expected = src
            .replace("blue = (first & 0x1F) * 8;\n", "do {\nblue = (first & 0x1F) * 8;\n} while (0);\n")
            .replace("blue = (second & 0x1F) * 8;\n", "do {\nblue = (second & 0x1F) * 8;\n} while (0);\n");
        assert!(run(src).contains(&expected));
        let both = expected
            .replace("red = (u32) (first & 0xF800) >> 8;\n",
                     "do {\nred = (u32) (first & 0xF800) >> 8;\n} while (0);\n")
            .replace("red = (u32) (second & 0xF800) >> 8;\n",
                     "do {\nred = (u32) (second & 0xF800) >> 8;\n} while (0);\n");
        assert!(!run(src).iter().any(|child| child.contains("do {\nred = (")));
        assert!(run(&expected).contains(&both));
        let unrelated = expected.replace("(second & 0x1F) * 8;", "(first & 0x1F) * 8;");
        assert!(!run(&unrelated).iter().any(|child| child.contains("do {\nred = (")));
        for changed in [
            src.replace("second & 0x7E0", "first & 0x7E0"),
            src.replace("blue = (second & 0x1F) * 8;\n", "blue = (second & 0x1F) * 8;\nred = 0;\n"),
            src.replace("publish(blue);", "publish(&blue);"),
            src.replace("while (keep_going);", "while (0);"),
        ] {
            assert!(!run(&changed).iter().any(|child| child.contains("do {\nblue = (")), "{changed}");
        }
    }

    #[test]
    fn weights_inlined_quad_shade_products_and_leaves_triangle_products_alone() {
        let arm = |case, channels, wrap| {
            let mut statements = String::new();
            for lane in 0..channels {
                let calc = format!("t = (s32) ((s16) color{lane} * scale) / 4096;\n");
                if wrap {
                    statements.push_str(&format!("do {{\n{calc}}} while (0);\n"));
                } else {
                    statements.push_str(&calc);
                }
                statements.push_str("shade = (u16) t;\n");
            }
            if channels == 11 {
                statements.push_str("shade = scale_shade(outlined, scale);\n");
            }
            format!("case {case}:\n{{\nif (scale != 0x1000) {{\n{statements}}}\n}}\nbreak;\n")
        };
        let function = |arms: &[String]| {
            format!("void f(void) {{\ndo {{\nswitch (mode) {{\n{}}}\n}} while (more);\n}}", arms.concat())
        };
        let source = function(&[arm(1, 12, false), arm(2, 11, false), arm(3, 9, false)]);
        let expected = function(&[arm(1, 12, true), arm(2, 11, true), arm(3, 9, false)]);
        let variants = |text: &str| {
            let input = cs(text);
            let loops = loop_bodies(text.as_bytes(), 0, text.len());
            quad_shade_scale_groups(&input, &cs("f"), &loops)
                .into_iter().map(|candidate| candidate.into_iter().collect::<String>()).collect::<Vec<_>>()
        };
        assert_eq!(variants(&source), vec![expected.clone()]);
        assert!(variants(&expected).is_empty());
        assert!(variants(&function(&[arm(1, 12, false), arm(2, 9, false)])).is_empty());
        assert!(variants(&source.replace("scale != 0x1000", "other != 0x1000")).is_empty());
    }

    #[test]
    fn wraps_scaled_field_store_without_grouping_other_fields() {
        let store = "M2C_FIELD(state, int *, 8) = cursor + (count << 5);";
        let src = format!(
            "void f(void) {{ while (n--) {{ {store} M2C_FIELD(state, int *, 12) = cursor; \
             M2C_FIELD(state, int *, 16) == cursor + (count << 5); }} }}"
        );
        assert_eq!(run(&src), [src.replace(store, &format!("do {{ {store} }} while (0);"))]);
    }
}
