//! loop_guard_value_sink: a value computed before a loop, used only inside one `if` within that loop, computed inside
//! the `if` instead (at each statement boundary up to its first use).
//!
//! GCC 2.7.2's loop pass (loop.c) moves a user variable's set out of a loop even where it might never run, when the
//! variable is used only in the basic block that sets it (`reg_in_basic_block_p`): the moved insns go just before the
//! inner loop's start, after the invariants it hoisted for the guard. Written before the loop, the same values are
//! computed early, live across the whole loop and take other registers. An SN64 2.7.2 display-list routine of 481
//! instructions computed two screen rows (`sy0 = 0x1E0 - (y >> 10)`) above a column loop whose `if` alone read
//! them: sinking both into the `if` (after its first macro, before the vertex writes) took the score from 5087 to 2326,
//! because the target computes them last in the row set-up. Before the guard's first statement it was 10859: where in
//! the guard the values are written decides where their uses fall in the loop's order, so every boundary is offered.
//!
//! Faithful only when recomputing gives the same value on every pass: the expression reads only locals and parameters
//! (no calls, no memory, no address-taken names), none of which is assigned between the old set and the loop's end, and
//! the variable is read nowhere but in the guard and assigned nowhere else.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines, mentions, words, Line};
use super::pattern_repairs::{group, re};
use super::RustRepairMeta;

const FAMILY: &str = "loop_guard_value_sink";

/// At most this many insertion points per moved run: the top of the guard and the boundaries up to the first use.
const MAX_POINTS: usize = 10;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_guard_value_sink",
    families: &["loop_guard_value_sink"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn depth_change(text: &[char]) -> isize {
    text.iter().map(|&c| if c == '{' { 1 } else if c == '}' { -1 } else { 0 }).sum()
}

/// The `{` line of the statement at `index`: the line itself when it ends with `{`, else the next line when that is `{`.
fn opening_of(body: &[Line], index: usize) -> Option<usize> {
    if body[index].stripped().ends_with(&['{']) {
        return Some(index);
    }
    (index + 1 < body.len() && body[index + 1].stripped() == ['{']).then_some(index + 1)
}

/// True when `text` assigns `name` (`=`, a compound `op=`, `++` or `--`).
fn assigns(text: &[char], name: &[char]) -> bool {
    let n: String = name.iter().collect();
    re(&format!(
        r"(?<![\w.>])(?:{n}\s*(?:<<|>>|[-+*/%&|^])?=(?!=)|{n}\s*(?:\+\+|--)|(?:\+\+|--)\s*{n}\b)"
    ))
    .search(text, 0)
    .is_some()
}

/// The names a function declares as plain scalars: its parameters and its body's declarations (`s32 a, *b;` excluded
/// when a pointer, since a write through another alias is out of the scan's sight anyway: only plain names qualify).
fn scalar_names(signature: &[char], body: &[Line]) -> Vec<Text> {
    let mut names = vec![];
    let item = re(r"(?:(?:const\s+|unsigned\s+|signed\s+)*[A-Za-z_]\w*\s+([A-Za-z_]\w*))\Z");
    for part in signature.split(|&c| c == ',') {
        let p: Text = part.iter().copied().filter(|&c| c != '\n').collect();
        let p = super::pattern_repairs::rstrip(&p);
        let start = p.iter().take_while(|c| c.is_whitespace()).count();
        if let Some(m) = item.match_at(&p[start..], 0) {
            names.push(group(&p[start..], &m, 1).to_vec());
        }
    }
    let decl = re(r"(?:(?:const\s+|unsigned\s+|signed\s+|register\s+)*[A-Za-z_]\w*\s+([A-Za-z_]\w*)\s*(?:=[^;]*)?;)\Z");
    for line in body {
        if let Some(m) = decl.match_at(line.stripped(), 0) {
            names.push(group(line.stripped(), &m, 1).to_vec());
        }
    }
    names
}

/// The identifiers `text` reads, without the letters of a number (`0x1E0`) and without C keywords.
fn names(text: &[char]) -> Vec<Text> {
    re(r"(?<![\w.])[A-Za-z_]\w*")
        .find_all(text)
        .into_iter()
        .map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec())
        .filter(|w| !words(w).is_empty())
        .collect()
}

/// `variants(source, name)`: one child per qualifying run of assignments and insertion point.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let open_paren = part.clean[..part.opening].iter().rposition(|&c| c == '(');
    let close_paren = part.clean[..part.opening].iter().rposition(|&c| c == ')');
    let (Some(lp), Some(rp)) = (open_paren, close_paren) else { return vec![] };
    if lp >= rp {
        return vec![];
    }
    let scalars = scalar_names(&part.clean[lp + 1..rp], &body);
    let set_re = re(r"(?:([A-Za-z_]\w*) = ([^;{}]*);)\Z");
    let call = re(r"\b(?!if\b|while\b|sizeof\b)[A-Za-z_]\w*\s*\(");
    let memory = re(r"->|\[|\.|&|(?:^|[^\w)\s]\s*|=\s*|\(\s*)\*");
    let loop_head = re(r"(?:for|while)\s*\(|do\b");
    // each assignment that qualifies on its own: (line, target, expression)
    let mut sets: Vec<(usize, Text, Text)> = vec![];
    for (i, line) in body.iter().enumerate() {
        let Some(hit) = set_re.match_at(line.stripped(), 0) else { continue };
        let (t, e) = (group(line.stripped(), &hit, 1).to_vec(), group(line.stripped(), &hit, 2).to_vec());
        if call.search(&e, 0).is_some() || memory.search(&e, 0).is_some() || mentions(&e, &t) {
            continue;
        }
        let operands = names(&e);
        if !scalars.contains(&t) || operands.iter().any(|w| !scalars.contains(w)) {
            continue;
        }
        sets.push((i, t, e));
    }
    // one run of consecutive assignments moved as a unit: its children, none when it does not qualify
    let plan = |first: usize, last: usize| -> Vec<(Text, Text)> {
        let mut out = vec![];
        let members: Vec<&(usize, Text, Text)> = sets.iter().filter(|s| first <= s.0 && s.0 <= last).collect();
        // the next loop in the same block after the run
        let mut depth = 0isize;
        let mut loop_line = None;
        for j in last + 1..body.len() {
            if depth == 0 && loop_head.match_at(body[j].stripped(), 0).is_some() {
                loop_line = Some(j);
                break;
            }
            depth += depth_change(&body[j].text);
            if depth < 0 {
                break;
            }
        }
        let Some(lh) = loop_line else { return vec![] };
        let Some(lo) = opening_of(&body, lh) else { return vec![] };
        let Some(lc) = block_end(&body, lo) else { return vec![] };
        let inside = |k: usize, a: usize, b: usize| a < k && k < b;
        // every target: read nowhere outside the loop body (its declaration and the run aside), assigned nowhere else
        let decl_line = |l: &Line, t: &[char]| {
            let tn: String = t.iter().collect();
            re(&format!(r"(?:(?:[A-Za-z_]\w*\s+)+\**\s*{tn}\s*;)\Z")).match_at(l.stripped(), 0).is_some()
        };
        let targets: Vec<&Text> = members.iter().map(|s| &s.1).collect();
        let ok = members.iter().all(|(_, t, e)| {
            body.iter().enumerate().all(|(k, l)| {
                (first <= k && k <= last) || decl_line(l, t) || inside(k, lo, lc) || !mentions(&l.text, t)
            }) && !body[lo + 1..lc].iter().any(|l| assigns(&l.text, t))
                && names(e).iter().all(|w| {
                    !targets.contains(&w)
                        && !body[last + 1..=lc].iter().any(|l| assigns(&l.text, w))
                        && !body.iter().any(|l| re(&format!(r"(?&)\s*{}\b", w.iter().collect::<String>())).search(&l.text, 0).is_some())
                })
        });
        if !ok {
            return vec![];
        }
        let used: Vec<usize> = (lo + 1..lc).filter(|&k| targets.iter().any(|t| mentions(&body[k].text, t))).collect();
        let (Some(&first_use), Some(&last_use)) = (used.first(), used.last()) else { return vec![] };
        // the innermost `if` in the loop whose body holds every use, its test reading none of them
        let mut guard = None;
        for g in lo + 1..first_use {
            if !body[g].stripped().starts_with(&cs("if (")) {
                continue;
            }
            let Some(go) = opening_of(&body, g) else { continue };
            let Some(gc) = block_end(&body, go) else { continue };
            if go < first_use && last_use < gc && !targets.iter().any(|t| mentions(&body[g].text, t)) {
                guard = Some((go, gc));
            }
        }
        let Some((go, gc)) = guard else { return vec![] };
        // the statement boundaries at the guard's own depth, from its top to the line holding the first use
        let mut points = vec![];
        let mut depth = 0isize;
        for k in go + 1..gc {
            if depth == 0 {
                let s = body[k].stripped();
                if !s.is_empty() && s[0] != '}' && s[0] != '{' && !s.starts_with(&cs("else")) {
                    points.push(k);
                }
            }
            if targets.iter().any(|t| mentions(&body[k].text, t)) {
                break;
            }
            depth += depth_change(&body[k].text);
        }
        if points.len() > MAX_POINTS {
            let keep = points.len() - (MAX_POINTS - 1);
            points.drain(1..keep);
        }
        let moved: Text = body[first..=last]
            .iter()
            .flat_map(|l| l.stripped().iter().copied().chain(std::iter::once('\n')))
            .collect();
        for &p in &points {
            let indent = body[p].indent().to_vec();
            let mut text = vec![];
            for stmt in moved.split(|&c| c == '\n').filter(|s| !s.is_empty()) {
                text.extend_from_slice(&indent);
                text.extend_from_slice(stmt);
                text.push('\n');
            }
            let cut = (body[first].start, body[last].end); // a line's `end` is past its newline
            out.push((cs(FAMILY), apply(source, &[(cut.0, cut.1, vec![]), (body[p].start, body[p].start, text)])));
        }
        out
    };
    // each line alone, then each longer run of consecutive lines that qualify alone (a run is judged by its own lines
    // only: `vtx = 0; base = 0;` stepped in the loop must not keep the `sy0`/`sy1` pair after them from moving)
    let mut out = vec![];
    let mut passing = vec![];
    for set in &sets {
        let children = plan(set.0, set.0);
        if !children.is_empty() {
            passing.push(set.0);
        }
        out.extend(children);
    }
    let mut k = 0;
    while k < passing.len() {
        let mut m = k;
        while m + 1 < passing.len() && passing[m + 1] == passing[m] + 1 {
            m += 1;
        }
        if m > k {
            out.extend(plan(passing[k], passing[m]));
        }
        k = m + 1;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_value_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const ROWS: &str = "void f(s32 y, s32 dh, s32 n) {
    s32 sy0;
    s32 sy1;
    s32 i;
    sy0 = 0x1E0 - (y >> 10);
    sy1 = 0x1E0 - ((y - dh) >> 10);
    for (i = 0; i < n; i++) {
        if (g(i) != 0) {
            h(i);
            k(sy0, sy1);
        }
    }
}
";

    #[test]
    fn sinks_rows_into_the_guard_at_each_boundary() {
        let children = run(ROWS);
        let both_after_call = "    for (i = 0; i < n; i++) {
        if (g(i) != 0) {
            h(i);
            sy0 = 0x1E0 - (y >> 10);
            sy1 = 0x1E0 - ((y - dh) >> 10);
            k(sy0, sy1);";
        assert!(children.iter().any(|c| c.contains(both_after_call)), "{children:#?}");
        let both_at_top = "        if (g(i) != 0) {
            sy0 = 0x1E0 - (y >> 10);
            sy1 = 0x1E0 - ((y - dh) >> 10);
            h(i);";
        assert!(children.iter().any(|c| c.contains(both_at_top)));
        // each line alone, and the pair: two points each
        assert_eq!(children.len(), 6);
        assert!(children.iter().all(|c| !c.contains("    sy0 = 0x1E0 - (y >> 10);\n    sy1") && c.matches("sy0 = ").count() == 1));
    }

    #[test]
    fn declines_when_an_operand_changes_in_the_loop() {
        let source = ROWS.replace("            h(i);\n", "            h(i);\n            y += 1;\n");
        assert!(run(&source).iter().all(|c| !c.contains("if (g(i) != 0) {\n            sy0")));
        assert!(run(&source).iter().all(|c| !c.contains("h(i);\n            sy0")));
    }

    #[test]
    fn declines_a_value_read_outside_the_guard_or_from_memory() {
        let outside = ROWS.replace("    for (i = 0;", "    m(sy0);\n    for (i = 0;");
        assert!(run(&outside).iter().all(|c| c.contains("    sy0 = 0x1E0 - (y >> 10);\n")));
        let load = ROWS.replace("sy1 = 0x1E0 - ((y - dh) >> 10);", "sy1 = p->y;");
        assert!(run(&load).iter().all(|c| c.contains("    sy1 = p->y;\n    for")));
        let call = ROWS.replace("sy1 = 0x1E0 - ((y - dh) >> 10);", "sy1 = q(y);");
        assert!(run(&call).iter().all(|c| c.contains("    sy1 = q(y);\n    for")));
    }

    #[test]
    fn declines_a_target_assigned_in_the_loop() {
        let source = ROWS.replace("            h(i);\n", "            h(i);\n            sy1 += 1;\n");
        let children = run(&source);
        assert!(children.iter().all(|c| c.contains("    sy1 = 0x1E0 - ((y - dh) >> 10);\n    for")), "{children:#?}");
    }

    #[test]
    fn a_stepped_neighbour_does_not_hold_the_pair_back() {
        // the case's layout: `base = 0;` (stepped in the loop, so it stays) just above the pair
        let source = ROWS
            .replace("    s32 i;\n", "    s32 i;\n    s32 base;\n")
            .replace("    sy0 = 0x1E0", "    base = 0;\n    sy0 = 0x1E0")
            .replace("            k(sy0, sy1);\n", "            k(sy0, sy1);\n            base += 4;\n");
        let children = run(&source);
        assert!(children.iter().all(|c| c.contains("    base = 0;\n    ")));
        assert!(children.iter().any(|c| c.contains("    base = 0;\n    for")
            && c.contains("            h(i);\n            sy0 = 0x1E0 - (y >> 10);\n            sy1 = 0x1E0")));
    }

    #[test]
    fn registered_and_dispatched() {
        let context = crate::registry::Context::new(ROWS, "f");
        assert_eq!(crate::registry::run("loop_guard_value_sink", &context).unwrap().len(), 6);
    }
}
