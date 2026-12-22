//! temporary_hoist_repairs.py: a sub-expression held in a temporary (declared, assigned before its statement, used in its
//! place). Complete except where the expression reader raises beyond ParseError or an integer outgrows 128 bits
//! (`variants` then returns `None`, the Python answers).
use super::arm_flow_kit::matching;
use super::csource::blank;
use super::expression_terms::{bare, chain, exact_regrouping, key, names, parse, pure, render, sites, Info, Node, Raise, Shape, Site, Ty, Types};
use super::pattern_repairs::re;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap, HashSet};

const LIMIT: usize = 48;
const HOISTED: &[&str] = &["+", "-", "*", "/", "%", "<<", ">>", "&", "|", "^"];

type R<T> = Result<T, Raise>;
type Edit = (usize, usize, String);

fn is_statement(kind: &str) -> bool {
    matches!(kind, "expr" | "return" | "if")
}

fn walk(node: &Node) -> Vec<&Node> {
    let mut v = vec![];
    node.walk(&mut v);
    v
}

fn fresh(source: &[char]) -> String {
    let used: HashSet<String> = re(r"[A-Za-z_]\w*").find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect();
    if !used.contains("temp") {
        return "temp".into();
    }
    let mut n = 2;
    while used.contains(&format!("temp{n}")) {
        n += 1;
    }
    format!("temp{n}")
}

fn loads(node: &Node) -> bool {
    walk(node).iter().any(|n| ["index", "member", "field"].contains(&n.kind.as_str()) || (n.kind == "unary" && n.op == "*"))
}

type P = *const Node;

struct Parent {
    ptr: P,
    paren: bool,
    start: usize,
    end: usize,
}

struct Statement {
    root: Box<Node>,
    top: Option<P>,
    has_call: bool,
    effects: bool,
    target: Option<Node>,
    parents: HashMap<P, Parent>,
    protected: HashSet<P>,
}

impl Statement {
    fn new(root: Node) -> Statement {
        let root = Box::new(root);
        let b = bare(&root);
        let top: Option<&Node> = if b.kind == "assign" { Some(b) } else { None };
        let top_ptr = top.map(|t| t as P);
        let all = walk(&root);
        let inner: Vec<&&Node> = all.iter().filter(|n| Some(**n as P) != top_ptr).collect();
        let has_call = inner.iter().any(|n| n.kind == "call");
        let effects = inner.iter().any(|n| matches!(n.kind.as_str(), "assign" | "postfix" | "comma") || (n.kind == "unary" && (n.op == "++" || n.op == "--")));
        let target = top.map(|t| bare(&t.kids[0]).clone());
        let target_ptr = top.map(|t| bare(&t.kids[0]) as P);
        let mut parents = HashMap::new();
        for n in &all {
            for kid in &n.kids {
                parents.insert(kid as P, Parent { ptr: *n as P, paren: n.kind == "paren", start: n.start, end: n.end });
            }
        }
        let mut protected: HashSet<P> = all.iter().filter(|n| n.kind == "unary" && n.op == "&").map(|n| bare(&n.kids[0]) as P).collect();
        if let Some(t) = target_ptr {
            protected.insert(t);
        }
        // `top` and `parents` hold addresses inside the boxed tree, which stays put.
        Statement { top: top_ptr, has_call, effects, target, parents, protected, root }
    }

    /// `outer(node)`: the span of the node with the parentheses around it.
    fn outer(&self, node: &Node) -> (usize, usize) {
        let mut span = (node.start, node.end);
        let mut parent = self.parents.get(&(node as P));
        while let Some(p) = parent {
            if !p.paren {
                break;
            }
            span = (p.start, p.end);
            parent = self.parents.get(&p.ptr);
        }
        span
    }

    fn clobbers(&self, dependencies: &BTreeSet<String>, register_pure: bool, types: &Types, private: &BTreeSet<String>) -> bool {
        let Some(target) = &self.target else { return false };
        if target.kind == "id" {
            return dependencies.contains(&target.op) || (!register_pure && !types.locals.contains(&target.op));
        }
        if register_pure {
            return false;
        }
        let mut base = target;
        while ["index", "member", "paren"].contains(&base.kind.as_str()) && (base.kind != "member" || base.op == ".") {
            base = &base.kids[0];
        }
        !(base.kind == "id" && private.contains(&base.op) && !dependencies.contains(&base.op))
    }
}

fn volatile_in(node: &Node, types: &Types) -> bool {
    walk(node).iter().any(|n| {
        (n.kind == "member" && matches!(&n.info, Some(Info::Name(x)) if types.volatile.contains(x)))
            || (n.kind == "field" && matches!(&n.info, Some(Info::Words(w)) if w.iter().any(|x| x == "volatile")))
    })
}

fn usable_ty(ty: &Option<Ty>, kinds: &[&str]) -> bool {
    match ty {
        None => false,
        Some(t) => kinds.contains(&t.kind) && !(t.kind == "ptr" && t.target.is_none()),
    }
}

struct Ctx<'a> {
    statement: &'a Statement,
    types: &'a Types,
    taken: &'a BTreeSet<String>,
}

impl Ctx<'_> {
    fn eligible<'n>(&self, node: &'n Node) -> R<Option<bool>> {
        if node.kind == "num" {
            let ty = self.types.of(node)?;
            return Ok(if matches!(&ty, Some(t) if t.kind == "float") { Some(true) } else { None });
        }
        if !["binary", "cast", "unary", "index", "member", "field"].contains(&node.kind.as_str()) {
            return Ok(None);
        }
        if node.kind == "binary" && !HOISTED.contains(&node.op.as_str()) {
            return Ok(None);
        }
        if node.kind == "unary" && !["-", "~", "*"].contains(&node.op.as_str()) {
            return Ok(None);
        }
        let ids = names(node);
        if !pure(node) || (ids.is_empty() && !loads(node)) {
            return Ok(None);
        }
        if ids.iter().any(|i| self.types.volatile.contains(i)) || volatile_in(node, self.types) {
            return Ok(None);
        }
        let ty = self.types.of(node)?;
        if !usable_ty(&ty, &["int", "float", "ptr"]) {
            return Ok(None);
        }
        let register_pure = !loads(node) && ids.iter().all(|i| self.types.locals.contains(i) && !self.taken.contains(i));
        if self.statement.has_call && !register_pure {
            return Ok(None);
        }
        Ok(Some(register_pure))
    }

    fn visit<'n>(&self, node: &'n Node, guarded: bool, found: &mut Vec<(&'n Node, bool)>) -> R<()> {
        if node.kind == "paren" {
            return self.visit(&node.kids[0], guarded, found);
        }
        if Some(node as P) == self.statement.top {
            for kid in &bare(&node.kids[0]).kids {
                self.visit(kid, guarded, found)?;
            }
            return self.visit(&node.kids[1], guarded, found);
        }
        if ["sizeof", "str", "id"].contains(&node.kind.as_str()) {
            return Ok(());
        }
        if node.kind == "unary" && node.op == "&" {
            return Ok(());
        }
        if node.kind == "binary" && (node.op == "&&" || node.op == "||") {
            self.visit(&node.kids[0], guarded, found)?;
            return self.visit(&node.kids[1], true, found);
        }
        if node.kind == "cond" {
            self.visit(&node.kids[0], guarded, found)?;
            self.visit(&node.kids[1], true, found)?;
            return self.visit(&node.kids[2], true, found);
        }
        if !guarded {
            if let Some(rp) = self.eligible(node)? {
                found.push((node, rp));
            }
        }
        let skip = if node.kind == "call" { 1 } else { 0 };
        for kid in node.kids.iter().skip(skip) {
            self.visit(kid, guarded, found)?;
        }
        Ok(())
    }
}

fn candidates<'n>(statement: &'n Statement, types: &Types, taken: &BTreeSet<String>) -> R<Vec<(&'n Node, bool)>> {
    let mut found = vec![];
    Ctx { statement, types, taken }.visit(&statement.root, false, &mut found)?;
    Ok(found)
}

fn line_indent(source: &[char], position: usize) -> Option<String> {
    let line = source[..position].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let prefix = &source[line..position];
    if prefix.iter().all(|&c| py_isspace(c)) { Some(prefix.iter().collect()) } else { None }
}

fn declaration_edit(source: &[char], all: &[Site], block: usize, tmp: &str, ty: &Ty) -> Edit {
    let text = if ty.spelling.ends_with('*') { format!("{}{tmp}", ty.spelling) } else { format!("{} {tmp}", ty.spelling) };
    let mut last: Option<&Site> = None;
    for site in all {
        if site.block != block {
            continue;
        }
        if !site.declaration {
            break;
        }
        if site.kind == "declaration" {
            last = Some(site);
        }
    }
    if let Some(last) = last {
        let indent = line_indent(source, last.start).unwrap_or_else(|| "  ".into());
        let mut after = last.end + 1;
        // a local of an unnamed record type ends its site at the record's `{`: go past the whole declaration
        if source.get(last.end) == Some(&'{') {
            let clean = blank(source);
            if let Some(close) = matching(&clean, last.end) {
                after = clean[close..].iter().position(|&c| c == ';').map_or(after, |at| close + at + 1);
            }
        }
        return (after, after, format!("\n{indent}{text};"));
    }
    let first = all.iter().find(|s| s.block == block);
    let indent = first.and_then(|f| line_indent(source, f.start)).unwrap_or_else(|| "  ".into());
    (block + 1, block + 1, format!("\n{indent}{text};"))
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> String {
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut s: Vec<char> = source.to_vec();
    for (start, end, text) in edits {
        let mut next: Vec<char> = s[..start].to_vec();
        next.extend(text.chars());
        next.extend_from_slice(&s[end.min(s.len())..]);
        s = next;
    }
    s.iter().collect()
}

fn assignment(source: &[char], site: &Site, tmp: &str, expression: &str) -> R<Edit> {
    let st = site.statement.ok_or(Raise)?;
    Ok(match line_indent(source, st) {
        Some(indent) => (st, st, format!("{tmp} = {expression};\n{indent}")),
        None => (st, st, format!("{tmp} = {expression}; ")),
    })
}

fn private(source: &[char], types: &Types) -> BTreeSet<String> {
    let blanked = blank(source);
    let (bs, be) = (types.body_start.min(blanked.len()), types.body_end.min(blanked.len()));
    let body: Vec<char> = if bs < be { blanked[bs..be].to_vec() } else { vec![] };
    let head: &[char] = match body.iter().position(|&c| c == '{') {
        Some(i) => &body[..i],
        None => &body,
    };
    let mut out = BTreeSet::new();
    for name in types.aggregates.intersection(&types.locals) {
        let uses = re(&format!(r"(?<![\w.>]){name}\b"));
        let before = re(r"\b(?!(?:return|case|else|sizeof)\b)\w+\s+$");
        let after = re(r"\s*(?:\[|\.)");
        let all_ok = uses.find_all(&body).iter().all(|m| {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            after.match_at(&body[e..], 0).is_some() || before.search(&body[s.saturating_sub(40)..s], 0).is_some()
        });
        if all_ok && uses.search(head, 0).is_none() {
            out.insert(name.clone());
        }
    }
    out
}

struct Shared<'a> {
    types: &'a Types,
    private: &'a BTreeSet<String>,
    all: &'a [Site],
    statements: &'a HashMap<usize, Statement>,
}

fn earliest(sh: &Shared, site: &Site, node: &Node, register_pure: bool) -> Option<Site> {
    let dependencies = names(node);
    let mut position: Option<Site> = None;
    for earlier in sh.all.iter().filter(|s| s.index < site.index).rev() {
        let other = sh.statements.get(&earlier.index);
        // a statement that only names something is the tail of `struct { ... } sp18;`, still a declaration
        let tail = earlier.kind == "expr" && other.is_some_and(|o| o.top.is_none() && !o.effects && !o.has_call);
        let stop = tail
            || earlier.block != site.block
            || !(earlier.kind == "expr" || earlier.kind == "if")
            || earlier.statement.is_none()
            || earlier.labeled
            || match other {
                None => true,
                Some(o) => o.effects || (o.has_call && !register_pure) || o.clobbers(&dependencies, register_pure, sh.types, sh.private),
            };
        if stop {
            break;
        }
        position = Some(earlier.clone());
    }
    position
}

fn run(sh: &Shared, site: &Site, statement: &Statement, node: &Node, register_pure: bool, tmp: &str) -> Vec<Edit> {
    let dependencies = names(node);
    if statement.clobbers(&dependencies, register_pure, sh.types, sh.private) {
        return vec![];
    }
    let wanted = key(node);
    let mut edits: Vec<Edit> = vec![];
    for later in sh.all {
        if later.index <= site.index {
            continue;
        }
        if later.block != site.block || !is_statement(&later.kind) || later.labeled || later.statement.is_none() {
            break;
        }
        let Some(other) = sh.statements.get(&later.index) else { break };
        if other.effects || (other.has_call && !register_pure) {
            break;
        }
        for n in walk(&other.root) {
            if n.kind == node.kind && !other.protected.contains(&(n as P)) && key(n) == wanted {
                let (a, b) = other.outer(n);
                edits.push((a, b, tmp.to_string()));
            }
        }
        if other.clobbers(&dependencies, register_pure, sh.types, sh.private) {
            break;
        }
    }
    let mut kept: Vec<Edit> = vec![];
    edits.sort();
    for e in edits {
        if kept.last().map_or(true, |k| e.0 >= k.1) {
            kept.push(e);
        }
    }
    kept
}

fn spine(node: &Node, out: &mut Vec<P>) {
    out.push(node as P);
    for kid in &node.kids {
        let inner = bare(kid);
        if inner.kind == "binary" && inner.op == node.op {
            spine(inner, out);
        }
    }
}

fn pairs(source: &[char], types: &Types, statement: &Statement, tmp: &str) -> R<Vec<(String, Edit, Ty)>> {
    let mut found = vec![];
    let mut covered: HashSet<P> = HashSet::new();
    for node in walk(&statement.root) {
        if node.kind != "binary" || covered.contains(&(node as P)) {
            continue;
        }
        let Some((op, operands, _shape)) = chain(node) else { continue };
        let mut sp = vec![];
        spine(node, &mut sp);
        covered.extend(sp);
        if operands.len() < 3 || operands.len() > 5 || !exact_regrouping(types, &op, &operands)? {
            continue;
        }
        if statement.has_call && !operands.iter().all(|o| !loads(o) && names(o).is_subset(&types.locals)) {
            continue;
        }
        if operands.iter().any(|o| names(o).iter().any(|n| types.volatile.contains(n))) {
            continue;
        }
        let texts: Vec<String> = operands.iter().map(|o| source[o.start..o.end].iter().collect()).collect();
        for i in 0..operands.len() {
            for j in i + 1..operands.len() {
                let pair = Node { kind: "binary".into(), op: op.clone(), kids: vec![operands[i].clone(), operands[j].clone()], start: operands[i].start, end: operands[j].end, info: None };
                let ty = types.of(&pair)?;
                if !usable_ty(&ty, &["int", "ptr"]) {
                    continue;
                }
                let held: Vec<String> = (0..operands.len()).filter(|&k| k != j).map(|k| if k == i { tmp.to_string() } else { texts[k].clone() }).collect();
                let mut shape = Shape::Leaf(0);
                for n in 1..held.len() {
                    shape = Shape::Pair(Box::new(shape), Box::new(Shape::Leaf(n)));
                }
                let text = render(&shape, &held, &op, true).ok_or(Raise)?;
                found.push((format!("{} {op} {}", texts[i], texts[j]), (node.start, node.end, text), ty.unwrap()));
            }
        }
    }
    Ok(found)
}

/// `variants(source, name, header, int_bits)`; `None` only where Python raises or an integer outgrows 128 bits.
pub fn variants(source: &[char], name: &[char], header: &[char], int_bits: Option<i64>) -> Option<Vec<(String, String)>> {
    go(source, name, header, int_bits).ok()
}

fn go(source: &[char], name: &[char], header: &[char], int_bits: Option<i64>) -> R<Vec<(String, String)>> {
    if !matches!(int_bits, None | Some(32)) {
        return Ok(vec![]);
    }
    let types = Types::new(source, name, header);
    if !types.ok {
        return Ok(vec![]);
    }
    let all = sites(source, &types);
    let typedefs: BTreeSet<String> = types.typedefs.keys().cloned().collect();
    let mut statements: HashMap<usize, Statement> = HashMap::new();
    for site in &all {
        if is_statement(&site.kind) || site.kind == "init" {
            if let Some(root) = parse(source, site.start, site.end, &typedefs)? {
                statements.insert(site.index, Statement::new(root));
            }
        }
    }
    let tmp = fresh(source);
    let private = private(source, &types);
    let (bs, be) = (types.body_start.min(source.len()), types.body_end.min(source.len()));
    let taken: BTreeSet<String> = {
        let rx = re(r"(?&)\s*([A-Za-z_]\w*)");
        let sl = if bs < be { &source[bs..be] } else { &source[0..0] };
        rx.find_all(sl).iter().map(|m| sl[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect()
    };
    let sh = Shared { types: &types, private: &private, all: &all, statements: &statements };
    let mut result: Vec<(String, String)> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(source.iter().collect());
    let mut add = |label: &str, edits: Vec<Edit>| {
        // Keep checking later expressions for parse errors, but the caller can
        // only see the first LIMIT unique sources.
        if result.len() == LIMIT {
            return;
        }
        let text = apply(source, edits);
        if seen.insert(text.clone()) {
            result.push((label.to_string(), text));
        }
    };
    let function_block = types.body_start;
    for site in &all {
        let Some(statement) = statements.get(&site.index) else { continue };
        if !is_statement(&site.kind) || site.statement.is_none() || statement.effects {
            continue;
        }
        let mut groups: Vec<(String, Vec<(&Node, bool)>)> = vec![];
        for (node, rp) in candidates(statement, &types, &taken)? {
            let k = key(node);
            match groups.iter_mut().find(|(g, _)| *g == k) {
                Some((_, v)) => v.push((node, rp)),
                None => groups.push((k, vec![(node, rp)])),
            }
        }
        for (_, occurrences) in &groups {
            let (first, register_pure) = occurrences[0];
            let ty = types.of(first)?.ok_or(Raise)?;
            let expression: String = source[first.start..first.end].iter().collect();
            let nodes: Vec<&Node> = occurrences.iter().map(|(n, _)| *n).collect();
            let hold = assignment(source, site, &tmp, &expression)?;
            let uses: Vec<Edit> = nodes.iter().map(|n| statement.outer(n)).map(|(a, b)| (a, b, tmp.clone())).collect();
            let decl = declaration_edit(source, &all, function_block, &tmp, &ty);
            let runs = run(&sh, site, statement, first, register_pure, &tmp);
            let cat = |head: Vec<Edit>, tail: &[Edit]| -> Vec<Edit> { head.into_iter().chain(tail.iter().cloned()).collect() };
            if first.kind != "num" || nodes.len() > 1 {
                add("temporary_hoist", cat(vec![hold.clone(), decl.clone()], &uses));
                if let Some(early) = earliest(&sh, site, first, register_pure) {
                    let up = assignment(source, &early, &tmp, &expression)?;
                    add("temporary_hoist", cat(vec![up.clone(), decl.clone()], &uses));
                    if site.block != function_block {
                        let bd = declaration_edit(source, &all, site.block, &tmp, &ty);
                        add("temporary_hoist_block", cat(vec![up, bd], &uses));
                    }
                }
                if site.block != function_block {
                    let bd = declaration_edit(source, &all, site.block, &tmp, &ty);
                    add("temporary_hoist_block", cat(vec![hold.clone(), bd], &uses));
                }
                if nodes.len() > 1 {
                    add("temporary_hoist", vec![hold.clone(), decl.clone(), uses[0].clone()]);
                }
            }
            if !runs.is_empty() {
                let mut e = cat(vec![hold.clone(), decl.clone()], &uses);
                e.extend(runs);
                add("temporary_hoist", e);
            }
        }
        for (expression, replacement, ty) in pairs(source, &types, statement, &tmp)? {
            let decl = declaration_edit(source, &all, function_block, &tmp, &ty);
            let hold = assignment(source, site, &tmp, &expression)?;
            add("temporary_hoist_pair", vec![hold, decl, replacement]);
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "temporary_hoist_repairs.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            let bits = match a.get(3) {
                None => None,
                Some(&"none") => None,
                Some(x) => Some(int(x) as i64),
            };
            let r = variants(&text(a[0]), &text(a[1]), &header, bits)?;
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(&t.chars().collect::<Vec<_>>())])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hoisted_local_stays_out_of_an_unnamed_record() {
        let source = cs("void f(s32 *p) {\n    s32 a;\n    struct { u32 b0 : 8; u32 b1 : 8; } sp18;\n\n    a = p[1] + p[2];\n    g(a, p[1] + p[2]);\n}\n");
        let got = variants(&source, &cs("f"), &cs(""), None).unwrap();
        assert!(!got.is_empty());
        for (_, text) in &got {
            assert!(text.contains("struct { u32 b0 : 8; u32 b1 : 8; } sp18;"), "{text}");
        }
    }
    use crate::modules::cs;

    #[test]
    fn later_hoists_keep_the_original_proposal_prefix() {
        let prefix = "int update(int a, int b) {\nint value;\n";
        let short_tail: String = (1..80).map(|i| format!("value = a + b * {i};\n")).collect();
        let short_source = format!("{prefix}{short_tail}return value;\n}}\n");
        let long_tail: String = (80..160).map(|i| format!("value = a + b * {i};\n")).collect();
        let long_source = format!("{prefix}{short_tail}{long_tail}return value;\n}}\n");
        let short = variants(&cs(&short_source), &cs("update"), &[], None).unwrap();
        let long = variants(&cs(&long_source), &cs("update"), &[], None).unwrap();
        assert_eq!(short.len(), LIMIT);
        assert_eq!(long.len(), LIMIT);
        for ((expected_family, expected), (actual_family, actual)) in short.iter().zip(&long) {
            assert_eq!(expected_family, actual_family);
            assert_eq!(expected, &actual.replace(&long_tail, ""));
        }
    }
}
