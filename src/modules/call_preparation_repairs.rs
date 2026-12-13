//! call_preparation_repairs.py: typed aggregate dispatch and bounded, independent argument-preparation bundles.
//! Public: [`records`], [`dispatch_calls`] (Python `dispatch`), [`bundles`], [`field_bundles`], [`variants`], [`explanation`]
//! (`explain` itself returns a dict and is only reachable through `explanation`). `None` (`ni`) where a flow nests beyond
//! `local_flow::MAX_DEPTH`, `dispatch_specialization` bails, or Python's `find` / `integer_abi` would raise.
use super::branch_call_support::{call, facts, local_expression, prototype};
use super::csource::{blank, find};
use super::dispatch_specialization;
use super::integer_abi;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_flow::{analyze, Node};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const FAMILIES: [&str; 4] =
    ["aggregate_pointer_dispatch", "call_preparation_bundle", "aggregate_call_preparation", "direct_field_call_preparation"];
const PREFIX: &str = "__repair_aggregate_call_";
const LIMIT: usize = 12;
const GUARD: &str = r"\b(?:volatile|restrict|asm|__asm__|__LINE__|setjmp|longjmp)\b";

type Records = BTreeMap<Text, BTreeSet<Text>>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn joined(header: &[char], source: &[char]) -> Text {
    let mut t = header.to_vec();
    t.push('\n');
    t.extend_from_slice(source);
    t
}
fn macros_of(text: &[char]) -> BTreeSet<Text> {
    let define = re_m(&format!(r"(?m)^\s*#\s*define\s+({IDENT})"));
    finditer(&define, text, 0, text.len()).iter().map(|m| group(text, m, 1).to_vec()).collect()
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn word_in(word: &[char], t: &[char]) -> bool {
    re(&format!(r"\b{}\b", esc(word))).search(t, 0).is_some()
}
/// `text[:at].rstrip()[-1:] not in ';{}'` (an empty prefix passes: `'' in ';{}'`).
fn bad_prefix(clean: &[char], at: usize) -> bool {
    match rstrip(&clean[..at]).last() {
        Some(c) => !";{}".contains(*c),
        None => false,
    }
}
fn combinations(n: usize, k: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut cur: Vec<usize> = vec![];
    fn go(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    go(0, n, k, &mut cur, &mut out);
    out
}

/// `records(context, arch=None)`: complete plain records only (typedef name to field names). `None`: `integer_abi.scalar` is not decidable.
pub fn records(context: &[char], arch: Option<&[char]>) -> Records {
    let mut found: Records = BTreeMap::new();
    let blanked = blank(context);
    let pattern = re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]+)\}}\s*({IDENT})\s*;"));
    for hit in finditer(&pattern, &blanked, 0, blanked.len()) {
        let mut fields: BTreeSet<Text> = BTreeSet::new();
        let mut broke = false;
        for member in group(&blanked, &hit, 1).split(|c| *c == ';').map(strip).filter(|m| !m.is_empty()) {
            let Some(m) = full(&format!(r"(.+?)\s+({IDENT})(\s*\[\s*[1-9][0-9]*\s*\])?"), 0, member) else {
                broke = true;
                break;
            };
            if integer_abi::scalar(group(member, &m, 1), context, arch, &[]).is_none() {
                broke = true;
                break;
            }
            fields.insert(group(member, &m, 2).to_vec());
        }
        if !broke && !fields.is_empty() {
            found.insert(group(&blanked, &hit, 2).to_vec(), fields);
        }
    }
    found
}

struct Site {
    node: Node,
    callee: Text,
    args: Vec<Text>,
    types: Vec<Text>,
}

/// `_calls(source, name, header)`: the part and every standalone void call with a matching explicit prototype.
fn calls(source: &[char], name: &[char], header: &[char]) -> Vec<Site> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(GUARD).search(&both, 0).is_some() {
        return vec![];
    }
    let Some(flow) = analyze(source, name, None, false) else { return vec![] };
    let macros = macros_of(&joined(header, source));
    let mut nodes = flow.nodes.clone();
    nodes.sort_by_key(|n| n.start);
    let mut out = vec![];
    for node in nodes {
        let Some((assigned, callee, args)) = call(&part, &node) else { continue };
        if assigned.is_some() || macros.contains(&callee) || callee.starts_with(&cs(PREFIX)) {
            continue;
        }
        if idents(slice(&part.clean, node.start, node.end)).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let mut ctx = joined(header, &[]);
        ctx.extend_from_slice(&source[..part.opening]);
        if let Some((ret, types)) = prototype(&ctx, &callee, None) {
            if ret == cs("void") && types.len() == args.len() && args.len() <= 6 {
                out.push(Site { node, callee, args, types });
            }
        }
    }
    out
}

/// `dispatch(source, name, header='', arch=None)`: pass addressable aggregates through pointer formals.
pub fn dispatch_calls(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Out> {
    let context = joined(header, source);
    if re(&esc(&cs(PREFIX))).search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let known = records(&context, arch);
    if known.is_empty() {
        return Some(vec![]);
    }
    let sites = calls(source, name, header);
    let mut result: Out = vec![];
    for site in sites {
        let Site { node, callee, args, types } = site;
        let aggregate: Vec<usize> = (0..types.len()).filter(|i| known.contains_key(&types[*i])).collect();
        if aggregate.is_empty()
            || types.iter().any(|t| {
                !known.contains_key(t)
                    && integer_abi::scalar(t, &context, arch, &[]).is_none()
                    && full(&format!(r"{IDENT}\s*\*"), 0, t).is_none()
            })
        {
            continue;
        }
        let bad = re(r"(?<![=!<>])=(?!=)|\+\+|--|[,{};?]");
        let callp = re(&format!(r"{IDENT}\s*\("));
        if args.iter().any(|a| bad.search(a, 0).is_some() || callp.search(a, 0).is_some()) {
            continue;
        }
        if aggregate.iter().any(|i| full(&format!(r"{IDENT}(?:\s*\[\s*{IDENT}\s*\])?"), 0, &args[*i]).is_none()) {
            continue;
        }
        let helper = format!("{PREFIX}{}_{}", st(name), st(&callee));
        if word_in(&cs(&helper), &context) {
            continue;
        }
        let params: Vec<String> =
            types.iter().enumerate().map(|(i, t)| format!("{}{}arg{i}", st(t), if aggregate.contains(&i) { " *" } else { " " })).collect();
        let forwarded: Vec<String> = (0..args.len()).map(|i| format!("{}arg{i}", if aggregate.contains(&i) { "*" } else { "" })).collect();
        let passed: Vec<String> =
            args.iter().enumerate().map(|(i, a)| if aggregate.contains(&i) { format!("&({})", st(a)) } else { st(a) }).collect();
        let definition = format!("static __inline__ void {helper}({}) {{ {}({}); }}\n", params.join(", "), st(&callee), forwarded.join(", "));
        let start = find(source, name)?.0;
        let candidate = edit(
            source,
            &[(start, start, cs(&definition)), (node.start, node.end, cs(&format!("{helper}({});", passed.join(", "))))],
        );
        result.push((FAMILIES[0].to_string(), candidate));
        if result.len() == 2 {
            break;
        }
    }
    Some(result)
}

/// `bundles(source, name, header='', arch=None)`: fold at most three adjacent scalar assignments into argument expressions.
pub fn bundles(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Out> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(f) = facts(source, name, header, arch).ok()? else { return Some(vec![]) };
    let (flow, scalars) = (f.flow, f.scalars);
    let mut nodes = flow.nodes.clone();
    nodes.sort_by_key(|n| n.start);
    let context = joined(header, source);
    let macros = macros_of(&context);
    let scalar_type = |v: &[char]| scalars.iter().find(|(k, _)| k == v).map(|(_, t)| t.clone());
    let mut result: Out = vec![];
    for (pos, node) in nodes.iter().enumerate() {
        let Some((assigned, callee, args)) = call(&part, node) else { continue };
        if assigned.is_some() || macros.contains(&callee) {
            continue;
        }
        if !(2..=6).contains(&args.len()) || args.iter().any(|a| !local_expression(a, &part, &scalars, &context, arch, false)) {
            continue;
        }
        if bad_prefix(&part.clean, node.start) {
            continue;
        }
        let mut prefix: Vec<(Node, Text, Text)> = vec![];
        let mut boundary = node.start;
        for prev in nodes[pos.saturating_sub(3)..pos].iter().rev() {
            if !strip(slice(&part.clean, prev.end, boundary)).is_empty() {
                break;
            }
            let text = slice(&part.clean, prev.start, prev.end);
            let Some(m) = full(&format!(r"\s*({IDENT})\s*=(?!=)\s*(.+);\s*"), crate::pyre::DOTALL, text) else { break };
            let (var, rhs) = (group(text, &m, 1), group(text, &m, 2));
            if scalar_type(var).is_none() || !local_expression(rhs, &part, &scalars, &context, None, true) {
                break;
            }
            if bad_prefix(&part.clean, prev.start) {
                break;
            }
            prefix.insert(0, (prev.clone(), var.to_vec(), strip(rhs).to_vec()));
            boundary = prev.start;
        }
        if prefix.is_empty() {
            continue;
        }
        let writes: BTreeSet<&Text> = prefix.iter().map(|p| &p.1).collect();
        if writes.len() != prefix.len() {
            continue;
        }
        if prefix.iter().any(|(_, _, rhs)| idents(rhs).iter().any(|w| writes.contains(w))) {
            continue;
        }
        let mut slots: Vec<usize> = vec![];
        for (_, var, _) in &prefix {
            let hits: Vec<usize> = (0..args.len()).filter(|i| word_in(var, &args[*i])).collect();
            if hits.len() != 1 || args[hits[0]] != *var {
                break;
            }
            slots.push(hits[0]);
        }
        if slots.len() != prefix.len() || slots.iter().collect::<BTreeSet<_>>().len() != slots.len() {
            continue;
        }
        for count in 1..=prefix.len() {
            for selected in combinations(prefix.len(), count) {
                let mut updated: Vec<String> = args.iter().map(|a| st(a)).collect();
                let mut changes: Vec<(usize, usize, Text)> = vec![];
                for i in selected {
                    let (prev, var, rhs) = &prefix[i];
                    updated[slots[i]] = format!("({} = ({})({}))", st(var), st(&scalar_type(var).unwrap()), st(rhs));
                    changes.push((prev.start, prev.end, vec![]));
                }
                let replacement = format!("{}({});", st(&callee), updated.join(", "));
                changes.push((node.start, node.end, cs(&replacement)));
                result.push((FAMILIES[1].to_string(), edit(source, &changes)));
                if result.len() == LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

/// `field_bundles(source, name, header='', arch=None)`: move independent fields of direct records into call arguments.
pub fn field_bundles(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Out> {
    let part = view(source, name);
    let f = facts(source, name, header, arch).ok()?;
    let (Some(part), Some(f)) = (part, f) else { return Some(vec![]) };
    let (flow, scalars) = (f.flow, f.scalars);
    let context = joined(header, source);
    let known = records(&context, arch);
    let mut nodes = flow.nodes.clone();
    nodes.sort_by_key(|n| n.start);
    let in_scalars = |v: &[char]| scalars.iter().any(|(k, _)| k == v);
    let mut result: Out = vec![];
    for (pos, node) in nodes.iter().enumerate() {
        let Some((assigned, callee, args)) = call(&part, node) else { continue };
        if assigned.is_some() || prototype(&context[..header.len() + 1 + part.opening], &callee, None).is_none() {
            continue;
        }
        let mut stores: Vec<(Node, Text, Text, usize)> = vec![];
        let mut boundary = node.start;
        for previous in nodes[pos.saturating_sub(2)..pos].iter().rev() {
            if !strip(slice(&part.clean, previous.end, boundary)).is_empty() {
                break;
            }
            let text = slice(&part.clean, previous.start, previous.end);
            let Some(m) = full(&format!(r"\s*({IDENT})\.({IDENT})\s*=(?!=)\s*({IDENT});\s*"), 0, text) else { break };
            let (obj, field, value) = (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec(), group(text, &m, 3).to_vec());
            let record = declared(&part, &obj, previous.start, header);
            let Some(record) = record.filter(|r| r.1.is_empty() && known.contains_key(&r.0)) else { break };
            if !in_scalars(&value) {
                break;
            }
            if !known[&record.0].contains(&field) || re(&format!(r"(?&)\s*\(*\s*{}\b", esc(&obj))).search(part.body(), 0).is_some() {
                break;
            }
            if bad_prefix(&part.clean, previous.start) {
                break;
            }
            let hits: Vec<usize> = (0..args.len()).filter(|i| word_in(&value, &args[*i])).collect();
            if hits.len() != 1 || args[hits[0]] != value {
                break;
            }
            if args.iter().any(|a| word_in(&obj, a)) {
                break;
            }
            stores.insert(0, (previous.clone(), obj, field, hits[0]));
            boundary = previous.start;
        }
        let pairs: BTreeSet<(&Text, &Text)> = stores.iter().map(|s| (&s.1, &s.2)).collect();
        if stores.is_empty() || pairs.len() != stores.len() {
            continue;
        }
        let mut broke = false;
        for arg in &args {
            if local_expression(arg, &part, &scalars, &context, arch, false) {
                continue;
            }
            let record = if full(IDENT, 0, arg).is_some() { declared(&part, arg, node.start, header) } else { None };
            if !record.is_some_and(|r| r.1.is_empty() && known.contains_key(&r.0)) {
                broke = true;
                break;
            }
        }
        if !broke {
            for size in 1..=stores.len() {
                for selected in combinations(stores.len(), size) {
                    let mut updated: Vec<String> = args.iter().map(|a| st(a)).collect();
                    let mut changes: Vec<(usize, usize, Text)> = vec![];
                    for &i in selected.iter().rev() {
                        let (previous, _, _, slot) = &stores[i];
                        let raw = strip(slice(source, previous.start, previous.end));
                        let mut e = raw.len();
                        while e > 0 && raw[e - 1] == ';' {
                            e -= 1;
                        }
                        updated[*slot] = format!("({}, {})", st(&raw[..e]), updated[*slot]);
                        changes.push((previous.start, previous.end, vec![]));
                    }
                    changes.push((node.start, node.end, cs(&format!("{}({});", st(&callee), updated.join(", ")))));
                    result.push((FAMILIES[3].to_string(), edit(source, &changes)));
                }
            }
        }
        if result.len() >= 6 {
            break;
        }
    }
    result.truncate(6);
    Some(result)
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Out> {
    let special = dispatch_specialization::variants(source, name, header, arch).ok()?;
    let mut result: Out = special.into_iter().map(|(f, t)| (f.to_string(), t)).collect();
    result.extend(dispatch_calls(source, name, header, arch)?);
    result.extend(bundles(source, name, header, arch)?);
    result.extend(field_bundles(source, name, header, arch)?);
    for (_, first) in result.clone().iter().take(2) {
        for (_, combined) in bundles(first, name, header, arch)?.into_iter().take(3) {
            result.push((FAMILIES[2].to_string(), combined));
        }
    }
    let mut unique: Out = vec![];
    for item in result {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

const REASONS: [(&str, &str); 10] = [
    ("function_not_parsed", "the focal function could not be parsed"),
    ("flow_not_parsed", "local control flow could not be parsed"),
    ("qualified_or_context_sensitive", "source or header contains qualifiers/context-sensitive operations blocked by the current guard"),
    ("opaque_macro", "a call contains an unexpanded macro; capture pinned preprocessing evidence"),
    ("missing_explicit_prototype", "the callee needs an explicit prototype"),
    ("unsupported_call_shape", "the call is outside the supported standalone void-call shape"),
    ("bundle_indirect_storage_needs_alias_proof", "argument-bundle movement needs alias proof for indirect storage"),
    ("no_supported_preparation_shape", "no supported independent preparation shape was generated"),
    ("no_complete_plain_aggregate_parameter", "no complete supported by-value record parameter was found"),
    ("no_standalone_call", "no supported standalone call was parsed"),
];

/// `explanation(source, name, header='', arch=None)`: the guard blockers behind an empty answer, or `''`.
pub fn explanation(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Text> {
    let part = view(source, name);
    let mut reasons: Vec<(&'static str, usize)> = vec![];
    fn decline(reasons: &mut Vec<(&'static str, usize)>, key: &'static str) {
        match reasons.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 += 1,
            None => reasons.push((key, 1)),
        }
    }
    let context = joined(header, source);
    match &part {
        None => decline(&mut reasons, "function_not_parsed"),
        Some(_) if re(GUARD).search(&context, 0).is_some() => decline(&mut reasons, "qualified_or_context_sensitive"),
        Some(part) => match analyze(source, name, None, false) {
            None => decline(&mut reasons, "flow_not_parsed"),
            Some(flow) => {
                let macros = macros_of(&context);
                let mut seen = 0;
                let known = records(&context, arch);
                for node in &flow.nodes {
                    let Some((assigned, callee, args)) = call(part, node) else { continue };
                    seen += 1;
                    if idents(slice(&part.clean, node.start, node.end)).iter().any(|w| macros.contains(w)) {
                        decline(&mut reasons, "opaque_macro");
                        continue;
                    }
                    let mut ctx = joined(header, &[]);
                    ctx.extend_from_slice(&source[..part.opening]);
                    match prototype(&ctx, &callee, None) {
                        None => decline(&mut reasons, "missing_explicit_prototype"),
                        Some((ret, types)) => {
                            if ret != cs("void") || !(types.len() == args.len() && args.len() <= 6) || assigned.is_some() {
                                decline(&mut reasons, "unsupported_call_shape")
                            } else if args.iter().any(|a| a.contains(&'*') || contains(a, "->") || a.contains(&'[')) {
                                decline(&mut reasons, "bundle_indirect_storage_needs_alias_proof")
                            } else if !types.iter().any(|t| known.contains_key(t)) {
                                decline(&mut reasons, "no_complete_plain_aggregate_parameter")
                            }
                        }
                    }
                }
                if seen == 0 {
                    decline(&mut reasons, "no_standalone_call");
                }
            }
        },
    }
    let candidates = variants(source, name, header, arch)?;
    if candidates.is_empty() && reasons.is_empty() {
        decline(&mut reasons, "no_supported_preparation_shape");
    }
    let quiet = ["no_standalone_call", "function_not_parsed", "flow_not_parsed"];
    if !candidates.is_empty() || reasons.is_empty() || reasons.iter().all(|(k, _)| quiet.contains(k)) {
        return Some(vec![]);
    }
    let reasons_text: Vec<&str> =
        reasons.iter().take(3).map(|(k, _)| REASONS.iter().find(|(r, _)| r == k).unwrap().1).collect();
    Some(cs(&format!("Call-dispatch guards: {}. This is not search-budget exhaustion.", reasons_text.join("; "))))
}

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    let arch = a.get(3).filter(|x| **x != "none").map(|x| text(x));
    let listed = |r: Option<Out>| match r {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        None => "ni".to_string(),
    };
    if a.len() < 2 || a.len() > 4 || a[0] == "none" || a[1] == "none" {
        return Some("ni".into());
    }
    Some(match name {
        "call_preparation_repairs.variants" => listed(variants(&text(a[0]), &text(a[1]), &header(2), arch.as_deref())),
        "call_preparation_repairs.dispatch" => listed(dispatch_calls(&text(a[0]), &text(a[1]), &header(2), arch.as_deref())),
        "call_preparation_repairs.bundles" => listed(bundles(&text(a[0]), &text(a[1]), &header(2), arch.as_deref())),
        "call_preparation_repairs.field_bundles" => listed(field_bundles(&text(a[0]), &text(a[1]), &header(2), arch.as_deref())),
        "call_preparation_repairs.explanation" => match explanation(&text(a[0]), &text(a[1]), &header(2), arch.as_deref()) {
            Some(t) => s(&t),
            None => "ni".to_string(),
        },
        _ => "ni".to_string(),
    })
}
