//! The separate values a function's locals hold, and the function written again with those values shared out among its
//! locals another way.
//!
//! GCC gives a register to a pseudo, and a C local is one pseudo however many unrelated values it holds in turn. Which
//! values share a local therefore decides what conflicts with what, which value is block-local (local-alloc, r0 first) and
//! which is global: when every instruction is right and only registers differ, the source usually named the same values
//! another way. `explode` splits every local into its webs (an assignment with the reads it reaches), `Webs::rewrite`
//! writes the function for a new sharing. A sharing is only accepted when no web is written while another web of the same
//! local is still wanted, so the program stays the same.
use super::cs;
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::scoped_locals::{liveness, read, Locals, Var};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

/// Where a web goes: the local with that number, or a new local (webs with the same number share it).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Home {
    Local(usize),
    New(usize),
}

#[derive(Clone, Debug)]
pub struct Webs {
    /// The function as written.
    pub written: Locals,
    /// The same with every web a variable of its own (`vars[web]` is a copy of its local's).
    pub apart: Locals,
    /// The local each web is written in.
    pub home: Vec<usize>,
}

fn find(up: &mut [usize], mut k: usize) -> usize {
    while up[k] != k {
        up[k] = up[up[k]];
        k = up[k];
    }
    k
}

/// `explode(source, name)`: `None` where `scoped_locals::read` has no advice.
pub fn explode(source: &[char], name: &[char]) -> Option<Webs> {
    let written = read(source, name)?;
    let (steps, vars) = (&written.steps, &written.vars);
    // definition 0..vars: the value a variable has on entry; then one per step and variable it writes
    let mut sites: Vec<(usize, usize)> = vec![];
    let mut site_of: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (k, step) in steps.iter().enumerate() {
        for &v in &step.writes {
            site_of.insert((k, v), vars.len() + sites.len());
            sites.push((k, v));
        }
    }
    let count = vars.len() + sites.len();
    let var_of = |d: usize| if d < vars.len() { d } else { sites[d - vars.len()].1 };
    let mut into: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); steps.len()];
    let entry = written.entry?;
    into[entry].extend(0..vars.len());
    let mut todo = vec![entry];
    let mut seen = vec![false; steps.len()];
    while let Some(k) = todo.pop() {
        seen[k] = true;
        let out: BTreeSet<usize> = into[k]
            .iter()
            .copied()
            .filter(|&d| !steps[k].sets.contains(&var_of(d)))
            .chain(steps[k].writes.iter().map(|&v| site_of[&(k, v)]))
            .collect();
        for &n in &steps[k].next {
            let before = into[n].len();
            into[n].extend(&out);
            if into[n].len() != before || !seen[n] {
                todo.push(n);
            }
        }
    }
    let mut up: Vec<usize> = (0..count).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut up, a), find(&mut up, b));
        up[a.max(b)] = a.min(b);
    };
    for (k, step) in steps.iter().enumerate() {
        for &v in &step.reads {
            let reaching: Vec<usize> = into[k].iter().copied().filter(|&d| var_of(d) == v).collect();
            for pair in reaching.windows(2) {
                join(pair[0], pair[1]);
            }
            // `x += 1`, or a write that may not happen: the old value and the new one are one web
            let in_place = step.writes.contains(&v) && !(step.sets.contains(&v) && simple_set(&written, step.span, v));
            if let (true, Some(&first)) = (in_place, reaching.first()) {
                join(first, site_of[&(k, v)]);
            }
        }
        for &v in &step.writes {
            if !step.sets.contains(&v) {
                if let Some(first) = into[k].iter().copied().find(|&d| var_of(d) == v) {
                    join(first, site_of[&(k, v)]);
                }
            }
        }
    }
    let roots: Vec<usize> = (0..count).map(|d| find(&mut up, d)).collect();
    // a variable's webs in the order their first definition stands
    let mut number: BTreeMap<usize, usize> = BTreeMap::new();
    let (mut home, mut apart_vars) = (vec![], vec![]);
    let mut mentions = vec![];
    let mut web = |root: usize, v: usize, home: &mut Vec<usize>, apart_vars: &mut Vec<Var>| {
        *number.entry(root).or_insert_with(|| {
            home.push(v);
            apart_vars.push(vars[v].clone());
            home.len() - 1
        })
    };
    for v in 0..vars.len() {
        if vars[v].param {
            web(roots[v], v, &mut home, &mut apart_vars);
        }
        if let (Some(_), Some(k)) = (vars[v].init, written.step_at(vars[v].at.0)) {
            web(roots[site_of[&(k, v)]], v, &mut home, &mut apart_vars);
        }
    }
    for &(s, e, v) in &written.mentions {
        let root = match written.step_at(s) {
            // unreachable, or in a declaration's array size: with the variable's first value
            None => roots[v],
            Some(k) => {
                let set = steps[k].writes.contains(&v) && (assigned_here(&written, e) || !steps[k].reads.contains(&v));
                if set { roots[site_of[&(k, v)]] } else { into[k].iter().copied().find(|&d| var_of(d) == v).map_or(roots[v], |d| roots[d]) }
            }
        };
        let w = web(root, v, &mut home, &mut apart_vars);
        mentions.push((s, e, w));
    }
    let mut apart = Locals { part: written.part.clone(), vars: apart_vars, mentions, steps: written.steps.clone(), entry: written.entry };
    for (k, step) in apart.steps.iter_mut().enumerate() {
        let old = &written.steps[k];
        let here: Vec<(usize, usize, usize)> = apart.mentions.iter().copied().filter(|m| old.span.0 <= m.0 && m.0 < old.span.1).collect();
        step.reads.clear();
        for &(_, e, w) in &here {
            let v = home[w];
            if old.reads.contains(&v) && !(old.writes.contains(&v) && assigned_here(&written, e)) {
                step.reads.insert(w);
            }
        }
        let of = |list: &BTreeSet<usize>| list.iter().filter_map(|&v| number.get(&roots[site_of[&(k, v)]]).copied()).collect();
        step.writes = of(&old.writes);
        step.sets = of(&old.sets);
        step.live_in.clear();
        step.live_out.clear();
    }
    liveness(&mut apart.steps);
    Some(Webs { written, apart, home })
}

/// Whether the mention ending at `end` is the target of a plain `=`.
fn assigned_here(l: &Locals, end: usize) -> bool {
    let clean = &l.part.clean;
    let at = (end..clean.len()).find(|&k| !py_isspace(clean[k])).unwrap_or(clean.len());
    clean.get(at) == Some(&'=') && clean.get(at + 1) != Some(&'=')
}

/// Whether the statement is `v = E;` and nothing else, so what `E` reads is the old value of `v`.
fn simple_set(l: &Locals, span: (usize, usize), v: usize) -> bool {
    let first = l.of(v).find(|m| span.0 <= m.0 && m.0 < span.1);
    let targets = l.of(v).filter(|m| span.0 <= m.0 && m.0 < span.1 && assigned_here(l, m.1)).count();
    first.is_some_and(|m| assigned_here(l, m.1) && targets == 1 && slice(&l.part.clean, span.0, m.0).iter().all(|&c| py_isspace(c) || c == '(' || c == '='  || c == '_' || c.is_alphanumeric()))
}

fn wide_integer(v: &Var) -> bool {
    v.stars == 0 && v.bytes() == Some(4)
}

/// Whether a value of `gone`'s type can be held in a `keep` and read back whole.
pub fn fits(keep: &Var, gone: &Var) -> bool {
    if keep.pinned || gone.pinned {
        return false;
    }
    if keep.base == gone.base && keep.stars == gone.stars {
        return true;
    }
    match (keep.bytes(), gone.bytes()) {
        (Some(4), Some(4)) => true,
        // a narrow value in a wider integer, cut to its size where it is set
        (Some(k), Some(g)) => g < k && keep.stars == 0 && gone.stars == 0 && (gone.unsigned() || k == 4 && !keep.unsigned()),
        _ => false,
    }
}

impl Webs {
    /// Whether these webs can share one variable.
    pub fn together(&self, webs: &[usize]) -> bool {
        webs.iter().enumerate().all(|(k, &a)| webs[k + 1..].iter().all(|&b| self.apart.disjoint(a, b)))
    }

    /// The function with each listed web moved to its new home, the others where they are. `None` when two webs that would
    /// share a variable clash, or a type can't hold the value, or a place can't be written.
    pub fn rewrite(&self, moves: &BTreeMap<usize, Home>) -> Option<Text> {
        self.rewrite_named(moves).map(|r| r.0)
    }

    /// `rewrite`, and the name each home got that is not one of the function's own.
    fn rewrite_named(&self, moves: &BTreeMap<usize, Home>) -> Option<(Text, BTreeMap<Home, Text>)> {
        let mut names = BTreeMap::new();
        let l = &self.written;
        let place = |w: usize| moves.get(&w).copied().unwrap_or(Home::Local(self.home[w]));
        let mut groups: BTreeMap<Home, Vec<usize>> = BTreeMap::new();
        for w in 0..self.home.len() {
            groups.entry(place(w)).or_default().push(w);
        }
        let mut edits: Vec<Edit> = vec![];
        let mut taken: BTreeSet<Text> = finditer(&re(&format!(r"\b{IDENT}\b")), &l.part.source, 0, l.part.source.len()).iter().map(|m| l.part.source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let mut above = String::new();
        // the locals whose initialiser became a statement
        let mut lifted: BTreeSet<usize> = BTreeSet::new();
        // the locals whose declaration goes: nothing is left in them
        let mut gone: BTreeSet<usize> = (0..l.vars.len()).filter(|&v| !l.vars[v].param && self.home.contains(&v) && !groups.contains_key(&Home::Local(v))).collect();
        for (home, webs) in &groups {
            if webs.iter().all(|&w| place(w) == Home::Local(self.home[w])) {
                continue;
            }
            if !self.together(webs) {
                return None;
            }
            let first = webs.iter().copied().find(|&w| Home::Local(self.home[w]) == *home).unwrap_or(webs[0]);
            let holder = match home {
                Home::Local(v) => &l.vars[*v],
                Home::New(_) => &l.vars[self.home[first]],
            };
            // seen under its own name at every mention?
            let mentions = || webs.iter().flat_map(|&w| self.apart.of(w).map(move |m| (m, w)));
            let mut name = holder.name.clone();
            let known = match home {
                Home::Local(v) => mentions().all(|((s, _), _)| l.known(&name, s) == Some(*v)) && webs.iter().all(|&w| self.home[w] == *v || l.vars[self.home[w]].init.is_none() || l.known(&name, l.vars[self.home[w]].at.0) == Some(*v)),
                Home::New(_) => false,
            };
            if !known {
                if holder.param {
                    return None;
                }
                let stem: String = name.iter().collect::<String>().trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches('_').into();
                let same = l.vars.iter().filter(|v| v.name == name).count();
                let whole = matches!(home, Home::Local(v) if same == 1 && !gone.contains(v));
                if !whole {
                    name = (2..).map(|n| cs(&format!("{stem}_{n}"))).find(|n| !taken.contains(n))?;
                }
                taken.insert(name.clone());
                names.insert(*home, name.clone());
                if let Home::Local(v) = home {
                    gone.insert(*v);
                }
                above.push_str(&format!("\n    {}{}{};", holder.spelled(), if holder.stars > 0 { "" } else { " " }, name.iter().collect::<String>()));
            }
            for &w in webs {
                let from = &l.vars[self.home[w]];
                if !fits(holder, from) {
                    return None;
                }
                if known && Home::Local(self.home[w]) == *home {
                    continue;
                }
                if self.respell(w, holder, &name, &mut edits)? {
                    lifted.insert(self.home[w]);
                }
            }
        }
        self.redeclare(&gone, &lifted, &mut edits);
        if !above.is_empty() {
            edits.push((l.part.opening + 1, l.part.opening + 1, cs(&above)));
        }
        let text = joined(&l.part.source, edits)?;
        (text != l.part.source).then_some((text, names))
    }

    /// The mentions of one web written as `name`, a variable of `holder`'s type; whether its initialiser became a statement.
    fn respell(&self, web: usize, holder: &Var, name: &[char], edits: &mut Vec<Edit>) -> Option<bool> {
        let l = &self.written;
        let clean = &l.part.clean;
        let from = &l.vars[self.home[web]];
        let plain: String = name.iter().collect();
        let same = holder.base == from.base && holder.stars == from.stars;
        let integers = wide_integer(holder) && wide_integer(from);
        let read = if same { plain.clone() } else { format!("(({}) {plain})", from.spelled()) };
        for (s, e) in self.apart.of(web) {
            if same {
                edits.push((s, e, name.to_vec()));
                continue;
            }
            let at = (e..clean.len()).find(|&k| !py_isspace(clean[k]))?;
            let two = (clean[at], clean[at + 1]);
            let end = || expression_end(clean, at + 1);
            if two.0 == '=' && two.1 != '=' {
                edits.push((s, e, name.to_vec()));
                if !integers {
                    let value = (at + 1..clean.len()).find(|&k| !py_isspace(clean[k]))?;
                    let end = end()?;
                    // kept whole when read back: the holder's own type for a word, the value's for a narrow one
                    let cast = if from.bytes() == Some(4) { holder.spelled() } else { from.spelled() };
                    edits.push((value, value, cs(&format!("({cast}) ("))));
                    edits.push((end, end, cs(")")));
                }
                continue;
            }
            let shift = matches!(two, ('<', '<') | ('>', '>')) && clean.get(at + 2) == Some(&'=');
            let compound = shift || two.1 == '=' && "+-*/%&|^".contains(two.0);
            let stepped = matches!(two, ('+', '+') | ('-', '-')) || s >= 2 && matches!(slice(clean, s - 2, s), ['+', '+'] | ['-', '-']);
            if integers && (stepped || compound && !matches!(two.0, '/' | '%' | '>')) {
                edits.push((s, e, name.to_vec()));
            } else if compound {
                let past = at + if shift { 3 } else { 2 };
                let end = expression_end(clean, past)?;
                if !matches!(clean.get(end), Some(';')) {
                    return None;
                }
                let operator: String = clean[at..past - 1].iter().collect();
                let cast = if from.bytes() == Some(4) { holder.spelled() } else { from.spelled() };
                edits.push((s, past, cs(&format!("{plain} = ({cast}) ({read} {operator} ("))));
                edits.push((end, end, cs("))")));
            } else if stepped {
                return None;
            } else {
                edits.push((s, e, cs(&read)));
            }
        }
        // the initialiser of its declaration is one more place it is set
        if let Some((from_at, to)) = from.init {
            let sets = l.step_at(from.at.0).is_some_and(|k| self.apart.steps[k].writes.contains(&web));
            if sets {
                let value: String = clean[from_at..to].iter().collect::<String>().trim().into();
                let cast = if same || integers { value.clone() } else if from.bytes() == Some(4) { format!("({}) ({value})", holder.spelled()) } else { format!("({}) ({value})", from.spelled()) };
                let at = self.after_declarations(self.home[web])?;
                edits.push((at, at, cs(&format!(" {plain} = {cast};"))));
                return Some(true);
            }
        }
        Some(false)
    }

    /// The place after the declarations that follow variable `v`'s, where its initialiser can stand as a statement: none of
    /// them has an initialiser of its own, which would then run first.
    fn after_declarations(&self, v: usize) -> Option<usize> {
        let l = &self.written;
        let me = &l.vars[v];
        let clean = &l.part.clean;
        let mut at = me.statement.1;
        loop {
            let next = (at..clean.len()).find(|&k| !py_isspace(clean[k]))?;
            let mut list = l.vars.iter().filter(|o| !o.param && o.statement.0 == next).peekable();
            if list.peek().is_none() {
                break;
            }
            if list.clone().any(|o| o.init.is_some()) {
                return None;
            }
            at = list.next()?.statement.1;
        }
        // names after it in its own statement are set after it
        if l.vars.iter().any(|o| !o.param && o.statement == me.statement && o.at.0 > me.at.0 && o.init.is_some()) {
            return None;
        }
        Some(at)
    }

    /// The declarations left without a value go, and so does an initialiser that became a statement.
    fn redeclare(&self, gone: &BTreeSet<usize>, lifted: &BTreeSet<usize>, edits: &mut Vec<Edit>) {
        let l = &self.written;
        let mut statements: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        for (v, var) in l.vars.iter().enumerate() {
            if !var.param {
                statements.entry(var.statement).or_default().push(v);
            }
        }
        for (span, list) in statements {
            let moved = |v: usize| lifted.contains(&v);
            if !list.iter().any(|&v| gone.contains(&v) || moved(v)) {
                continue;
            }
            let source = &l.part.source;
            let head = l.vars[list[0]].item.0;
            let rest: Vec<String> = list
                .iter()
                .filter(|v| !gone.contains(v))
                .map(|&v| {
                    let var = &l.vars[v];
                    let (from, to) = if moved(v) { (var.item.0, var.at.1) } else { var.item };
                    source[from..to].iter().collect::<String>().trim().to_string()
                })
                .collect();
            if rest.is_empty() {
                let mut from = span.0;
                while from > 0 && matches!(source[from - 1], ' ' | '\t') {
                    from -= 1;
                }
                if from > 0 && source[from - 1] == '\n' {
                    from -= 1;
                }
                edits.push((from, span.1, vec![]));
            } else {
                let mut from = head;
                while from > span.0 && py_isspace(source[from - 1]) {
                    from -= 1;
                }
                edits.push((from, span.1 - 1, cs(&format!(" {}", rest.join(", ")))));
            }
        }
    }
}

/// `apart(source, name)`: every value in a local of its own, and for each new local the one its value came from. What a compile
/// of it says about a local it says about one value; `share` then puts the values together again another way.
pub fn apart(source: &[char], name: &[char]) -> Option<(Text, Vec<(Text, Text)>)> {
    let webs = explode(source, name)?;
    let mut first = BTreeSet::new();
    // a local's first value keeps the local
    let moves: BTreeMap<usize, Home> = (0..webs.home.len())
        .filter(|&w| !first.insert(webs.home[w]) && !webs.written.vars[webs.home[w]].pinned)
        .map(|w| (w, Home::New(w)))
        .collect();
    if moves.is_empty() {
        return Some((source.to_vec(), vec![]));
    }
    let (text, names) = webs.rewrite_named(&moves)?;
    let origin = |h: &Home| match h { Home::New(w) => webs.home[*w], Home::Local(v) => *v };
    Some((text, names.iter().map(|(h, n)| (n.clone(), webs.written.vars[origin(h)].name.clone())).collect()))
}

/// `share(source, name, groups)`: the locals of each group written as one, as far as their values never clash: a local that
/// clashes with one already in the group stays by itself. The one that can hold the others gives its type, a parameter first.
pub fn share(source: &[char], name: &[char], groups: &[Vec<Text>]) -> Option<Text> {
    let webs = explode(source, name)?;
    let vars = &webs.written.vars;
    let homes = &webs.home;
    let of = |v: usize| (0..homes.len()).filter(move |&w| homes[w] == v);
    let mut moves = BTreeMap::new();
    for group in groups {
        let list: Vec<usize> = group.iter().filter_map(|n| (0..vars.len()).find(|&k| vars[k].name == *n && !vars[k].pinned)).collect();
        let mentions = |v: usize| webs.written.of(v).count();
        let mut keepers = list.clone();
        keepers.sort_by_key(|&k| (!vars[k].param, list.iter().filter(|&&o| !fits(&vars[k], &vars[o])).count(), std::cmp::Reverse(mentions(k))));
        let Some(&keep) = keepers.first() else { continue };
        let mut held: Vec<usize> = of(keep).collect();
        for &v in &list {
            if v == keep || vars[v].param || !fits(&vars[keep], &vars[v]) {
                continue;
            }
            let more: Vec<usize> = held.iter().copied().chain(of(v)).collect();
            if webs.together(&more) {
                moves.extend(of(v).map(|w| (w, Home::Local(keep))));
                held = more;
            }
        }
    }
    webs.rewrite(&moves)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "value_webs.apart" => Some(opt(apart(&text(a[0]), &text(a[1])), |(t, names)| tuple(&[s(&t), list(&names, |(n, o)| tuple(&[s(n), s(o)]))]))),
        "value_webs.share" => {
            let groups: Vec<Vec<Text>> = items(a[2]).iter().map(|g| items(g).iter().map(|n| text(n)).collect()).collect();
            Some(opt(share(&text(a[0]), &text(a[1]), &groups), |t| s(&t)))
        }
        _ => None,
    }
}

/// The end of the assignment expression that starts at `at`: the `;`, `,` or closing bracket that ends it.
fn expression_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for k in at..clean.len() {
        match clean[k] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return Some(k),
            ')' | ']' | '}' => depth -= 1,
            ';' | ',' if depth == 0 => return Some(k),
            _ => {}
        }
    }
    None
}

/// The edits applied, those at one place joined in order (insertions before what replaces text there); `None` when two
/// overlap.
fn joined(source: &[char], mut edits: Vec<Edit>) -> Option<Text> {
    // what closes at a place (an empty edit that ends an expression) was pushed after what opens there
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out: Vec<Edit> = vec![];
    for (from, to, text) in edits {
        match out.last_mut() {
            Some(last) if last.0 == from => {
                last.1 = last.1.max(to);
                last.2.extend(text);
            }
            Some(last) if last.1 > from => return None,
            _ => out.push((from, to, text)),
        }
    }
    Some(edit(source, &out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn webs(source: &str) -> Webs {
        explode(&cs(source), &cs("f")).expect("webs")
    }

    fn named(w: &Webs, name: &str) -> Vec<usize> {
        (0..w.home.len()).filter(|&k| w.apart.vars[k].name == cs(name)).collect()
    }

    fn put(w: &Webs, moves: &[(usize, Home)]) -> Option<String> {
        w.rewrite(&moves.iter().copied().collect()).map(|t| t.iter().collect())
    }

    const ARMS: &str = "void f(T *o) {\n    T *c;\n    c = o->next;\n    if (o->x) {\n        s32 h;\n        h = o->y << 8;\n        o->z = 1;\n        g(h);\n    } else {\n        g(c->z);\n    }\n}\n";

    #[test]
    fn an_arms_integer_goes_into_the_pointer_that_is_dead_there() {
        let w = webs(ARMS);
        let out = put(&w, &[(named(&w, "h")[0], Home::Local(w.home[named(&w, "c")[0]]))]).unwrap();
        assert!(out.contains("c = (T *) (o->y << 8);") && out.contains("g(((s32) c));") && !out.contains("s32 h;"), "{out}");
    }

    #[test]
    fn a_value_still_wanted_is_not_overwritten() {
        let w = webs(&ARMS.replace("        g(c->z);\n    }\n", "    }\n    g(c->z);\n"));
        assert_eq!(put(&w, &[(named(&w, "h")[0], Home::Local(w.home[named(&w, "c")[0]]))]), None);
    }

    #[test]
    fn one_local_with_two_values_is_split() {
        let w = webs("void f(u8 *p) {\n    s32 a, b;\n    a = p[0];\n    g(a);\n    a = p[1];\n    if (a) a += 2;\n    b = a;\n    g(b);\n}\n");
        assert_eq!(named(&w, "a").len(), 2);
        let out = put(&w, &[(named(&w, "a")[1], Home::New(0))]).unwrap();
        assert!(out.contains("{\n    s32 a_2;\n    s32 a, b;\n    a = p[0];\n    g(a);\n    a_2 = p[1];\n    if (a_2) a_2 += 2;\n    b = a_2;"), "{out}");
    }

    #[test]
    fn arms_that_declare_their_own_share_one_above_them() {
        let w = webs("void f(u8 *p) {\n    if (p[0]) {\n        s32 r = p[1];\n        g(r);\n    } else {\n        s32 r;\n        r = p[2];\n        h(r);\n    }\n}\n");
        let r = named(&w, "r");
        let out = put(&w, &[(r[1], Home::Local(w.home[r[0]]))]).unwrap();
        assert!(out.starts_with("void f(u8 *p) {\n    s32 r_2;\n    if (p[0]) { r_2 = p[1];\n        g(r_2);\n    } else {\n        r_2 = p[2];"), "{out}");
    }

    #[test]
    fn values_come_apart_and_go_together_another_way() {
        let source = "void f(T *p) {\n    s32 a, b;\n    T *q;\n    a = p->m[0];\n    g(a);\n    a = p->m[1];\n    b = a + 1;\n    g(b, a);\n    q = p->n;\n    h(q);\n}\n";
        let (one, names) = apart(&cs(source), &cs("f")).unwrap();
        assert_eq!(names, [(cs("a_2"), cs("a"))]);
        let text: String = one.iter().collect();
        assert!(text.contains("s32 a_2;") && text.contains("a_2 = p->m[1];\n    b = a_2 + 1;"), "{text}");
        let group = |names: &[&str]| names.iter().map(|n| cs(n)).collect::<Vec<_>>();
        let two: String = share(&one, &cs("f"), &[group(&["a", "a_2", "b", "q"])]).unwrap().iter().collect();
        // `b` is set while `a_2` is wanted, so it stays
        assert!(two.contains("a_2 = p->m[1];\n    b = a_2 + 1;") && two.contains("a_2 = (s32) (p->n);\n    h(((T *) a_2));"), "{two}");
    }

    #[test]
    fn a_result_may_take_over_the_operand_it_is_made_from() {
        let w = webs("void f(s32 n) {\n    s32 a;\n    u32 b;\n    a = g(n);\n    b = a + 1;\n    h(b >> 2);\n}\n");
        let out = put(&w, &[(named(&w, "b")[0], Home::Local(w.home[named(&w, "a")[0]]))]).unwrap();
        assert!(out.contains("a = a + 1;\n    h(((u32) a) >> 2);"), "{out}");
    }

    #[test]
    fn a_byte_is_cut_where_it_is_set_and_a_word_never_goes_into_a_byte() {
        let w = webs("void f(s32 n) {\n    s32 a;\n    u8 b;\n    a = g(n);\n    h(a);\n    b = n + 1;\n    h(b);\n}\n");
        let (a, b) = (named(&w, "a")[0], named(&w, "b")[0]);
        assert!(put(&w, &[(b, Home::Local(w.home[a]))]).unwrap().contains("a = (u8) (n + 1);\n    h(((u8) a));"));
        assert_eq!(put(&w, &[(a, Home::Local(w.home[b]))]), None);
    }
}
