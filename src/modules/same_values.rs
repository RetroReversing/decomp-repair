//! A child that only renames locals (splits one into two, or folds two into one) must leave every read seeing the value
//! it saw: the same assignments reach it. One that does not is another program (a loop counter read after its new web
//! was split off, a temporary taking a variable still wanted), however much closer it compiles.
use super::scoped_locals::{read, Locals};
use super::pattern_repairs::re;
use std::collections::BTreeSet;
use std::rc::Rc;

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

fn choice(locals: &Locals, k: usize) -> bool {
    let text = &locals.part.clean[locals.steps[k].span.0..locals.steps[k].span.1];
    re(r"&&|\|\||\?").search(text, 0).is_some()
}

/// Which assignments reach each step's entry. An assignment is a (variable, step) pair, `usize::MAX` standing for the value
/// the function began with; they are numbered variable by variable, and a step holds a bit for each that reaches it.
struct Reach {
    at: Vec<usize>,
    /// the numbers of each variable's assignments
    of: Vec<std::ops::Range<usize>>,
    into: Vec<Vec<u64>>,
}

impl Reach {
    /// The steps whose assignment to `var` reaches step `k`.
    fn places(&self, k: usize, var: usize) -> impl Iterator<Item = usize> + '_ {
        self.of[var].clone().filter(move |&d| self.into[k][d / 64] >> (d % 64) & 1 != 0).map(|d| self.at[d])
    }
}

fn reaching(locals: &Locals) -> Reach {
    let steps = &locals.steps;
    let mut writers: Vec<Vec<usize>> = vec![vec![]; locals.vars.len()];
    for (k, step) in steps.iter().enumerate() {
        for &v in &step.writes {
            writers[v].push(k);
        }
    }
    let (mut at, mut of) = (vec![], vec![]);
    for list in &writers {
        let from = at.len();
        at.extend_from_slice(list);
        at.push(usize::MAX);
        of.push(from..at.len());
    }
    let words = at.len().div_ceil(64);
    let set = |bits: &mut [u64], d: usize| bits[d / 64] |= 1 << (d % 64);
    let mut gens = vec![vec![0u64; words]; steps.len()];
    let mut kills = vec![vec![0u64; words]; steps.len()];
    for (k, step) in steps.iter().enumerate() {
        // an assignment in one arm of a choice leaves what was there
        let sure = step.writes.iter().filter(|_| !choice(locals, k));
        for &v in step.sets.iter().chain(sure) {
            of[v].clone().for_each(|d| set(&mut kills[k], d));
        }
        for &v in &step.writes {
            let own = of[v].clone().find(|&d| at[d] == k).unwrap_or_default();
            set(&mut gens[k], own);
        }
    }
    let mut into = vec![vec![0u64; words]; steps.len()];
    if let Some(entry) = locals.entry {
        of.iter().for_each(|r| set(&mut into[entry], r.end - 1));
        let mut todo: Vec<usize> = (0..steps.len()).rev().collect();
        let mut out = vec![0u64; words];
        while let Some(k) = todo.pop() {
            for w in 0..words {
                out[w] = into[k][w] & !kills[k][w] | gens[k][w];
            }
            for &n in &steps[k].next {
                let mut more = false;
                for w in 0..words {
                    more |= out[w] & !into[n][w] != 0;
                    into[n][w] |= out[w];
                }
                if more {
                    todo.push(n);
                }
            }
        }
    }
    Reach { at, of, into }
}

/// What a read can hold: the constants and the assignments (by the place of their statement, the same in both texts) it
/// may come from. A plain copy `a = b;` holds what `b` held there, so reading the copy for the original is no change.
fn values(l: &Locals, t: &[Token], reach: &Reach, k: usize, var: usize, seen: &mut BTreeSet<(usize, usize)>, out: &mut BTreeSet<Vec<char>>) {
    for at in reach.places(k, var) {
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

type Values = Option<BTreeSet<Vec<char>>>;

/// What one text says of its locals. The source's is kept while its children are read, each token's values once.
struct Analysis {
    locals: Locals,
    tokens: Vec<Token>,
    reach: Reach,
    reads: Vec<std::cell::OnceCell<Values>>,
}

impl Analysis {
    fn of(text: &[char], name: &[char]) -> Option<Analysis> {
        let locals = read(text, name)?;
        let tokens = tokens(&locals);
        let reach = reaching(&locals);
        let reads = tokens.iter().map(|_| Default::default()).collect();
        Some(Analysis { locals, tokens, reach, reads })
    }

    /// The values the variable named at token `at` can hold there, `None` where it is not read.
    fn read_at(&self, at: usize) -> &Values {
        self.reads[at].get_or_init(|| {
            let (l, word) = (&self.locals, &self.tokens[at]);
            let v = word.1?;
            let k = l.step_at(word.2)?;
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
            values(l, &self.tokens, &self.reach, k, v, &mut BTreeSet::new(), &mut out);
            Some(out)
        })
    }
}

/// Whether `child` is anything but a renaming of `source`'s locals, or one that leaves every read its values.
pub fn renames_keep_values(source: &[char], child: &[char], name: &[char]) -> bool {
    if source == child || *crate::index::cached(source, "same_values.skeleton", || Rc::new(skeleton(source))) != skeleton(child) {
        return true;
    }
    let key = format!("same_values.{}", name.iter().collect::<String>());
    let parent = crate::index::cached(source, &key, || Rc::new(Analysis::of(source, name)));
    let (Some(a), Some(b)) = (parent.as_ref(), Analysis::of(child, name)) else { return true };
    let (x, y) = (&a.tokens, &b.tokens);
    if x.len() != y.len() || x.iter().zip(y).any(|(p, q)| p.1.is_some() != q.1.is_some() || (p.1.is_none() && p.0 != q.0)) {
        return true;
    }
    // the same statements in another order are a move, which other guards judge
    if statements(x) == statements(y) {
        return true;
    }
    // Which way through `a && (t = f()) && ..` sets `t` is not followed, so such a name is not judged
    let chosen = |l: &Locals, v: usize| (0..l.steps.len()).any(|k| l.steps[k].writes.contains(&v) && !l.steps[k].sets.contains(&v) && choice(l, k));
    if x.iter().zip(y).any(|(p, q)| p.0 != q.0 && (p.1.is_some_and(|v| chosen(&a.locals, v)) || q.1.is_some_and(|v| chosen(&b.locals, v)))) {
        return true;
    }
    // the reads of a name the source never set hold nothing to keep
    let unset: Vec<char> = "unset".chars().collect();
    // the values each statement reads, whatever order it names them in
    let mut held: std::collections::BTreeMap<usize, (Vec<&BTreeSet<Vec<char>>>, Vec<&BTreeSet<Vec<char>>>)> = Default::default();
    for at in 0..x.len() {
        let (Some(p), Some(q)) = (a.read_at(at), b.read_at(at)) else { continue };
        let Some(k) = a.locals.step_at(x[at].2) else { continue };
        if p.len() == 1 && p.contains(&unset) {
            continue;
        }
        let entry = held.entry(k).or_default();
        entry.0.push(p);
        entry.1.push(q);
    }
    let kept = held.into_values().all(|(mut p, mut q)| {
        p.sort();
        q.sort();
        p == q
    });
    kept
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
