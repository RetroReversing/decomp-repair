//! A child that only renames locals (splits one into two, or folds two into one) must leave every read seeing the value
//! it saw: the same assignments reach it. One that does not is another program (a loop counter read after its new web
//! was split off, a temporary taking a variable still wanted), however much closer it compiles.
use super::scoped_locals::{read, Locals};
use super::pattern_repairs::re;
use std::collections::BTreeSet;

/// A token of the body, and the variable it mentions.
type Token = (Vec<char>, Option<usize>, usize);

/// The tokens of `locals`'s function: declarations without an initialiser and `do { } while (0)` fences left out.
fn tokens(locals: &Locals) -> Vec<Token> {
    let part = &locals.part;
    let mut clean = part.clean.clone();
    for v in &locals.vars {
        if !v.param && v.init.is_none() {
            clean[v.statement.0..v.statement.1].fill(' ');
        }
    }
    let fence = re(r"\bdo\s*\{|\}\s*while\s*\(\s*0\s*\)\s*;");
    let body: String = clean[part.opening..part.end.min(clean.len())].iter().collect();
    // a fence's braces and words say nothing of a value
    let mut chars: Vec<char> = body.chars().collect();
    let found: Vec<(usize, usize)> = super::pattern_repairs::finditer(&fence, &chars, 0, chars.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    for (a, b) in found {
        chars[a..b].fill(' ');
    }
    let word = re(r"[A-Za-z0-9_]+|[^\sA-Za-z0-9_]");
    super::pattern_repairs::finditer(&word, &chars, 0, chars.len())
        .iter()
        .map(|m| {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            let at = part.opening + a;
            let var = locals.mentions.iter().find(|x| x.0 == at).map(|x| x.2);
            (chars[a..b].to_vec(), var, at)
        })
        .collect()
}

/// For every step, the (variable, step that assigned it) pairs that reach its entry; `usize::MAX` stands for the value
/// the function began with.
fn choice(locals: &Locals, k: usize) -> bool {
    let text = &locals.part.clean[locals.steps[k].span.0..locals.steps[k].span.1];
    re(r"&&|\|\||\?").search(text, 0).is_some()
}

fn reaching(locals: &Locals) -> Vec<BTreeSet<(usize, usize)>> {
    let steps = &locals.steps;
    let mut into: Vec<BTreeSet<(usize, usize)>> = vec![BTreeSet::new(); steps.len()];
    let Some(entry) = locals.entry else { return into };
    into[entry] = (0..locals.vars.len()).map(|v| (v, usize::MAX)).collect();
    let mut todo: Vec<usize> = (0..steps.len()).rev().collect();
    while let Some(k) = todo.pop() {
        let mut out: BTreeSet<(usize, usize)> = into[k].iter().copied().filter(|d| !(steps[k].sets.contains(&d.0) || steps[k].writes.contains(&d.0) && !choice(locals, k))).collect();
        out.extend(steps[k].writes.iter().map(|&v| (v, k)));
        for &n in &steps[k].next {
            let before = into[n].len();
            into[n].extend(out.iter().copied());
            if into[n].len() != before {
                todo.push(n);
            }
        }
    }
    into
}

/// What a read can hold: the constants and the assignments (by the place of their statement, the same in both texts) it
/// may come from. A plain copy `a = b;` holds what `b` held there, so reading the copy for the original is no change.
fn values(l: &Locals, t: &[Token], reach: &[BTreeSet<(usize, usize)>], k: usize, v: usize, seen: &mut BTreeSet<(usize, usize)>, out: &mut BTreeSet<Vec<char>>) {
    for &(var, at) in reach[k].iter().filter(|d| d.0 == v) {
        if at == usize::MAX {
            let began = if l.vars[var].param { format!("param {}", l.vars[var].name.iter().collect::<String>()) } else { "unset".to_string() };
            out.insert(began.chars().collect());
            continue;
        }
        if !seen.insert((var, at)) {
            continue;
        }
        let (from, to) = l.steps[at].span;
        // tokens stand in the order of the text
        let first = t.partition_point(|w| w.2 < from);
        let words: Vec<&Token> = t[first..].iter().take_while(|w| w.2 < to).filter(|w| w.0 != [';']).collect();
        let plain = words.len() >= 3 && words[words.len() - 2].0 == ['='] && words[words.len() - 3].1 == Some(var);
        let right = words.last().filter(|_| plain);
        match right {
            Some(w) if w.1.is_some() => values(l, t, reach, at, w.1.unwrap_or_default(), seen, out),
            Some(w) if w.0[0].is_ascii_digit() => {
                out.insert(w.0.clone());
            }
            _ => {
                out.insert(format!("at {first}").chars().collect());
            }
        }
    }
}

/// The statements of a text, sorted: two texts with the same ones hold them in another order.
fn statements(tokens: &[Token]) -> Vec<Vec<Vec<char>>> {
    let mut out: Vec<Vec<Vec<char>>> = vec![vec![]];
    for t in tokens {
        if matches!(t.0.as_slice(), [';'] | ['{'] | ['}']) {
            out.push(vec![]);
        } else if let Some(last) = out.last_mut() {
            last.push(t.0.clone());
        }
    }
    out.retain(|s| !s.is_empty());
    out.sort();
    out
}

/// The text with every name one letter, spaces, plain declarations and one-shot loops left out: two texts with the
/// same skeleton can differ only in names, and only those are worth reading.
fn skeleton(text: &[char]) -> Vec<char> {
    let whole: String = text.iter().collect();
    let plain = re(r"(?m:^)[ \t]*(?!(?:return|goto|else)\b)(?:[A-Za-z_]\w*[ \t*]+)+[A-Za-z_]\w*[ \t]*;[ \t]*(?:\n|\Z)|\bdo\s*\{|\}\s*while\s*\(\s*0\s*\)\s*;");
    let chars: Vec<char> = whole.chars().collect();
    let cut = super::pattern_repairs::finditer(&plain, &chars, 0, chars.len());
    let mut out = Vec::with_capacity(chars.len());
    let (mut at, mut next) = (0, 0);
    while at < chars.len() {
        if cut.get(next).is_some_and(|m| m[0] == Some(at)) {
            at = cut[next][1].unwrap_or(at + 1);
            next += 1;
            continue;
        }
        let c = chars[at];
        if c.is_alphanumeric() || c == '_' {
            let start = at;
            while at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_') {
                at += 1;
            }
            if c.is_ascii_digit() {
                out.extend_from_slice(&chars[start..at]);
            } else {
                out.push('I');
            }
            continue;
        }
        if !c.is_whitespace() {
            out.push(c);
        }
        at += 1;
    }
    out
}

/// Whether `child` is anything but a renaming of `source`'s locals, or one that leaves every read its values.
pub fn renames_keep_values(source: &[char], child: &[char], name: &[char]) -> bool {
    if source == child || skeleton(source) != skeleton(child) {
        return true;
    }
    let (Some(a), Some(b)) = (read(source, name), read(child, name)) else { return true };
    let (x, y) = (tokens(&a), tokens(&b));
    if x.len() != y.len() || x.iter().zip(&y).any(|(p, q)| p.1.is_some() != q.1.is_some() || (p.1.is_none() && p.0 != q.0)) {
        return true;
    }
    // the same statements in another order are a move, which other guards judge
    if statements(&x) == statements(&y) {
        return true;
    }
    // Which way through `a && (t = f()) && ..` sets `t` is not followed, so such a name is not judged
    let chosen = |l: &Locals, v: usize| (0..l.steps.len()).any(|k| l.steps[k].writes.contains(&v) && !l.steps[k].sets.contains(&v) && choice(l, k));
    if x.iter().zip(&y).any(|(p, q)| p.0 != q.0 && (p.1.is_some_and(|v| chosen(&a, v)) || q.1.is_some_and(|v| chosen(&b, v)))) {
        return true;
    }
    // the reads of a name the source never set hold nothing to keep
    let unset: Vec<char> = "unset".chars().collect();
    let (ra, rb) = (reaching(&a), reaching(&b));
    // the values each statement reads, whatever order it names them in
    let reads = |l: &Locals, t: &[Token], r: &[BTreeSet<(usize, usize)>], at: usize| -> Option<BTreeSet<Vec<char>>> {
        let (word, k) = (&t[at], l.step_at(t[at].2)?);
        let v = word.1?;
        if l.vars[v].pinned || !l.steps[k].reads.contains(&v) {
            return None;
        }
        // a step that assigns the name itself, then reads it in the same expression, is read after its own write
        let text = &l.part.clean[l.steps[k].span.0..l.steps[k].span.1];
        if l.steps[k].writes.contains(&v) && re(r"&&|\|\||,|\?").search(text, 0).is_some() {
            return None;
        }
        // a plain assignment's left side reads nothing
        let mut after = word.2 + word.0.len();
        while l.part.clean.get(after).is_some_and(|c| c.is_whitespace()) {
            after += 1;
        }
        if l.part.clean.get(after) == Some(&'=') && l.part.clean.get(after + 1) != Some(&'=') {
            return None;
        }
        let mut out = BTreeSet::new();
        values(l, t, r, k, v, &mut BTreeSet::new(), &mut out);
        Some(out)
    };
    let mut held: std::collections::BTreeMap<usize, (Vec<BTreeSet<Vec<char>>>, Vec<BTreeSet<Vec<char>>>)> = Default::default();
    for at in 0..x.len() {
        let (Some(p), Some(q)) = (reads(&a, &x, &ra, at), reads(&b, &y, &rb, at)) else { continue };
        let Some(k) = a.step_at(x[at].2) else { continue };
        let entry = held.entry(k).or_default();
        if p.len() == 1 && p.contains(&unset) {
            continue;
        }
        entry.0.push(p);
        entry.1.push(q);
    }
    held.into_values().all(|(mut p, mut q)| {
        p.sort();
        q.sort();
        p == q
    })
}

/// The modules that rename locals only to steer the compiler's registers: each was seen writing children that read
/// another value. A module that means to change what is read (the wrong local m2c chose) does not belong here, and
/// nor does a rule, which carries its own evidence.
const RENAMING: &[&str] = &[
    "arm_scratch_merge", "arm_scratch_repairs", "branch_constant_idle_local", "byte_flag_chain", "call_result_one_local",
    "dead_local_reuse", "dead_scratch_reuse", "disjoint_local_merge_repairs", "entry_web_split", "float_local_merge",
    "guard_tail_repairs", "live_range_retarget_repairs", "local_into_float_parameter", "local_split_reuse",
    "local_web_split", "one_web_split", "region_local_split", "result_into_consumed_operand", "saved_register_cascade",
    "set_once_local_reuse", "statement_shape_repairs", "symbol_offset_struct_view", "target_local_repairs",
];

/// A module's answer (`[source, ..]` or `[(family, source), ..]` on the wire) without the children that
/// `renames_keep_values` refuses, for a module in `RENAMING`; anything else as it came.
pub fn filter(name: &str, args: &[&str], answer: Option<String>) -> Option<String> {
    let raw = answer?;
    let asked = name.strip_suffix(".variants").is_some_and(|module| RENAMING.contains(&module)) && args.len() > 1;
    let Some(crate::value::Value::List(items)) = (asked).then(|| crate::value::Value::parse_wire(&raw)).flatten() else { return Some(raw) };
    let (source, function) = (super::fmt::text(args[0]), super::fmt::text(args[1]));
    let count = items.len();
    let kept: Vec<_> = items
        .into_iter()
        .filter(|item| {
            let child = match item {
                crate::value::Value::Str(text) => Some(text),
                other => match other.items() {
                    Some([_, crate::value::Value::Str(text)]) => Some(text),
                    _ => None,
                },
            };
            child.map_or(true, |text| renames_keep_values(&source, &text.chars().collect::<Vec<_>>(), &function))
        })
        .collect();
    if kept.len() == count {
        return Some(raw);
    }
    Some(crate::value::Value::List(kept).to_wire())
}

#[cfg(test)]
mod tests {
    fn keeps(source: &str, child: &str) -> bool {
        let c = |s: &str| s.chars().collect::<Vec<_>>();
        super::renames_keep_values(&c(source), &c(child), &c("f"))
    }

    #[test]
    fn a_web_of_its_own_may_be_split_off() {
        let two = "void f(void) {\n    s32 a;\n    a = g();\n    h(a);\n    a = i();\n    h(a);\n}\n";
        assert!(keeps(two, "void f(void) {\n    s32 a;\n    s32 b;\n    a = g();\n    h(a);\n    b = i();\n    h(b);\n}\n"));
    }

    #[test]
    fn a_split_that_leaves_a_read_behind_is_refused() {
        let loop_ = "void f(void) {\n    s32 a;\n    a = 0;\nl:\n    if (a < 3) {\n        a = a + 1;\n        goto l;\n    }\n}\n";
        let split = "void f(void) {\n    s32 a;\n    s32 b;\n    a = 0;\nl:\n    if (a < 3) {\n        b = a + 1;\n        goto l;\n    }\n}\n";
        assert!(!keeps(loop_, split));
    }

    #[test]
    fn a_merge_into_a_variable_still_wanted_is_refused() {
        let two = "void f(void) {\n    s32 a;\n    s32 b;\n    a = g();\n    b = i();\n    if (b) {\n        k();\n    }\n    h(a);\n}\n";
        let one = "void f(void) {\n    s32 a;\n    a = g();\n    a = i();\n    if (a) {\n        k();\n    }\n    h(a);\n}\n";
        assert!(!keeps(two, one));
        let dead = "void f(void) {\n    s32 a;\n    s32 b;\n    a = g();\n    h(a);\n    b = i();\n    h(b);\n}\n";
        assert!(keeps("void f(s32 a, s32 b) {\n    h(a * b);\n}\n", "void f(s32 a, s32 b) {\n    h(b * a);\n}\n"));
        let copy = "void f(void) {\n    s32 a;\n    s32 b;\n    a = g();\n    b = a;\n    h(a);\n    k(b);\n}\n";
        assert!(keeps(copy, "void f(void) {\n    s32 a;\n    s32 b;\n    a = g();\n    b = a;\n    h(b);\n    k(b);\n}\n"));
        assert!(keeps(dead, "void f(void) {\n    s32 a;\n    a = g();\n    h(a);\n    a = i();\n    h(a);\n}\n"));
    }

    #[test]
    fn only_a_renaming_modules_answer_is_filtered() {
        let source = "void f(void) {\n    s32 a;\n    a = 0;\nl:\n    if (a < 3) {\n        a = a + 1;\n        goto l;\n    }\n}\n";
        let child = "void f(void) {\n    s32 a;\n    s32 b;\n    a = 0;\nl:\n    if (a < 3) {\n        b = a + 1;\n        goto l;\n    }\n}\n";
        let wire = |t: &str| crate::value::Value::Str(t.to_string()).to_wire();
        let args = [wire(source), wire("f")];
        let args = [args[0].as_str(), args[1].as_str()];
        let answer = Some(format!("[{}]", wire(child)));
        assert_eq!(super::filter("local_web_split.variants", &args, answer.clone()).as_deref(), Some("[]"));
        assert_eq!(super::filter("another.variants", &args, answer.clone()), answer);
    }
}
