//! missing_call_argument_local.py: a call m2c left an argument short, given the local that already holds the value the
//! target passes. MIPS only. The target's own `_constant` is re-read here (target_call_arity_repairs keeps it private).
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, split_args, view, View};
use super::pattern_repairs::{close_paren, finditer, re};
use super::target_call_arity_repairs::{instructions, V};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
const FAMILY: &str = "missing_call_argument_local";
const LIMIT: usize = 4;
const ARGREG: [&str; 4] = ["a0", "a1", "a2", "a3"];
const LOADS: [&str; 7] = ["lw", "lh", "lhu", "lb", "lbu", "lwu", "ld"];
const MOVES: [&str; 4] = ["move", "addu", "daddu", "or"];
const IDENT: &str = r"[A-Za-z_]\w*";
const QUALIFIER: &str = r"(?:(?:const|volatile|unsigned|signed|struct|union|enum)\s+)";
const NOT_TYPES: [&str; 9] = ["return", "goto", "case", "else", "do", "sizeof", "typedef", "extern", "static"];

/// A Python exception (`int(text, 0)` refusing a literal): the whole call is `ni`.
type R<T> = Result<T, ()>;
type Setup = (String, Text);
type Regs = Vec<(String, Setup)>;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn gt(t: &[char], m: &Hit, k: usize) -> Option<Text> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}

fn fullm(p: &str, t: &[char]) -> Option<Hit> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn esc(t: &[char]) -> String {
    txt(&escape(t))
}

fn words(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn joined(t: &[char]) -> Text {
    let w = words(t);
    let mut out = vec![];
    for (i, x) in w.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(x);
    }
    out
}

/// `int(text, 0)` with a sign: `Err` where Python raises.
fn int0(text: &[char]) -> R<i128> {
    let (neg, t) = match text.first() {
        Some('-') => (true, &text[1..]),
        _ => (false, text),
    };
    let v: i128 = if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let mut v: i128 = 0;
        for c in &t[2..] {
            v = v.checked_mul(16).and_then(|x| x.checked_add(c.to_digit(16)? as i128)).ok_or(())?;
        }
        v
    } else {
        if t.is_empty() || !t.iter().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        if t.len() > 1 && t[0] == '0' {
            if t.iter().all(|&c| c == '0') { 0 } else { return Err(()) }
        } else {
            txt(t).parse::<i128>().map_err(|_| ())?
        }
    };
    Ok(if neg { -v } else { v })
}

/// `target_call_arity_repairs._constant(op, args)` with no `bases`.
fn constant(op: &str, args: &[char]) -> R<Option<V>> {
    if ["lb", "lbu", "lh", "lhu", "lw"].contains(&op) {
        if let Some(load) = fullm(r"\$\w+\s*,\s*(?:%lo\(\s*(\w+)\s*\)|(?:0x0|0)?)\(\$(\w+)\)", args) {
            return Ok(gt(args, &load, 1).map(V::Sym));
        }
    }
    if ["addiu", "ori", "daddiu"].contains(&op) {
        if let Some(m) = fullm(r"\$\w+\s*,\s*\$zero\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))", args) {
            return Ok(Some(V::Int(int0(&gt(args, &m, 1).unwrap())?)));
        }
    }
    if op == "move" && fullm(r"\$\w+\s*,\s*\$zero", args).is_some() {
        return Ok(Some(V::Int(0)));
    }
    if ["addu", "or", "daddu"].contains(&op) && fullm(r"\$\w+\s*,\s*\$zero\s*,\s*\$zero", args).is_some() {
        return Ok(Some(V::Int(0)));
    }
    Ok(None)
}

/// `target_call_arity_repairs._number`.
fn number(v: &V) -> Text {
    match v {
        V::Sym(s) => s.clone(),
        V::Int(i) => cs(&if *i > 9 { format!("0x{:X}", i) } else { format!("{}", i) }),
    }
}

fn index_of(reg: &str) -> Option<usize> {
    ARGREG.iter().position(|r| *r == reg)
}

fn setup_of<'a>(regs: &'a Regs, reg: &str) -> Option<&'a Setup> {
    regs.iter().find(|(r, _)| r == reg).map(|(_, s)| s)
}

fn count_of(regs: &Regs) -> usize {
    regs.iter().filter_map(|(r, _)| index_of(r).map(|i| i + 1)).max().unwrap_or(0)
}

/// `setups(asm)`: for each `jal` in order, the last instruction that wrote each argument register since the previous call.
const STORES: [&str; 12] = ["sb", "sh", "sw", "swl", "swr", "sd", "sdl", "sdr", "swc1", "sdc1", "sc", "scd"];

/// A higher argument register read into a lower one (`sll $a1, $a3, 16`) only staged that value (`addu $a3, $a0` in
/// the prologue parked it): it is not an argument of the call, so it no longer counts.
fn staged_through(written: &mut Regs, dest: &str, args: &[char]) {
    for source in args.split(|&c| c == ',').skip(1) {
        let source = strip(source);
        let Some(register) = source.strip_prefix(&['$']).map(txt) else { continue };
        if ARGREG.contains(&register.as_str()) && ARGREG.contains(&dest) && register.as_str() > dest {
            written.retain(|(name, _)| *name != register);
        }
    }
}

fn setups(asm: &[char]) -> Vec<(Text, Regs)> {
    let dest_re = re(r"\$(\w+)");
    let mut found: Vec<(Text, Regs)> = vec![];
    let mut written: Regs = vec![];
    let mut pending: Option<Text> = None;
    // what the registers held at the last conditional branch: its target resumes from there after the other arm's `j`
    let mut branched: Regs = vec![];
    let mut resume = false;
    let put = |w: &mut Regs, k: String, v: Setup| match w.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = v,
        None => w.push((k, v)),
    };
    for (op, args) in instructions(asm) {
        let dest = dest_re.match_at(&args, 0).map(|m| txt(&args[m[2].unwrap()..m[3].unwrap()]));
        let writes = dest.as_ref().filter(|d| ARGREG.contains(&d.as_str()) && !(STORES.contains(&op.as_str()) || op.starts_with('b') || op.starts_with('j')));
        if let Some(p) = pending.take() {
            if let Some(d) = writes {
                staged_through(&mut written, d, &args);
                put(&mut written, d.clone(), (op.clone(), args.clone()));
            }
            found.push((p, std::mem::take(&mut written)));
            continue;
        }
        if op == "jal" {
            let head: Text = args.split(|&c| c == '+').next().unwrap().to_vec();
            pending = Some(strip(&head).to_vec());
            continue;
        }
        if let Some(d) = writes {
            staged_through(&mut written, d, &args);
            put(&mut written, d.clone(), (op.clone(), args.clone()));
        }
        if std::mem::take(&mut resume) {
            // this was the delay slot of an unconditional jump
            written = branched.clone();
        }
        if op == "j" || op == "b" {
            resume = !branched.is_empty();
        } else if op.starts_with('b') && op != "break" {
            branched = written.clone();
        }
    }
    found
}

/// `_offset(setup)`: the offset a load into the register reads at.
fn offset_of(setup: Option<&Setup>) -> R<Option<i128>> {
    let Some((op, args)) = setup else { return Ok(None) };
    if !LOADS.contains(&op.as_str()) {
        return Ok(None);
    }
    let r = re(r"\$(\w+)\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))?\(\$\w+\)$");
    let Some(m) = r.match_at(args, 0) else { return Ok(None) };
    match gt(args, &m, 2) {
        Some(t) => Ok(Some(int0(&t)?)),
        None => Ok(Some(0)),
    }
}

fn blocks(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut stack = vec![];
    for pos in opening..end {
        if clean[pos] == '{' {
            stack.push(pos);
        } else if clean[pos] == '}' && !stack.is_empty() {
            out.push((stack.pop().unwrap(), pos));
        }
    }
    out
}

struct Var {
    name: Text,
    kind: Text,
    declared: usize,
    scope: (usize, usize),
}

fn re_param() -> Regex {
    re(&format!(r"(?:\s*({QUALIFIER}*{IDENT}(?:\s+|\s*(?:\*\s*)+))({IDENT})\s*)\Z"))
}

fn variables(part: &View, signature: &[Text]) -> Vec<Var> {
    // name -> Some(var) or None (shadowed), in insertion order
    let mut found: Vec<(Text, Option<Var>)> = vec![];
    let whole = (part.opening, part.end - 1);
    fn put(found: &mut Vec<(Text, Option<Var>)>, name: Text, v: Option<Var>) {
        match found.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = v,
            None => found.push((name, v)),
        }
    }
    for param in signature {
        if let Some(hit) = re_param().match_at(param, 0) {
            let kind = gt(param, &hit, 1).unwrap();
            let name = gt(param, &hit, 2).unwrap();
            let first = words(&kind)[0].clone();
            if !NOT_TYPES.contains(&txt(&first).as_str()) {
                put(&mut found, name.clone(), Some(Var { name, kind: joined(&kind), declared: part.opening, scope: whole }));
            }
        }
    }
    let bl = blocks(&part.clean, part.opening, part.end);
    let decl = re(&format!(r"({QUALIFIER}*{IDENT}(?:\s+|\s*(?:\*\s*)+))({IDENT})\s*(?=[;=])"));
    for hit in finditer(&decl, &part.clean, part.opening + 1, part.end - 1) {
        let start = hit[0].unwrap();
        let mut end = start;
        while end > part.opening && py_isspace(part.clean[end - 1]) {
            end -= 1;
        }
        let prefix_last = if end > part.opening { Some(part.clean[end - 1]) } else { None };
        let kind = gt(&part.clean, &hit, 1).unwrap();
        let name = gt(&part.clean, &hit, 2).unwrap();
        let first = txt(&words(&kind)[0]);
        if prefix_last.is_some_and(|c| !";{}".contains(c)) || NOT_TYPES.contains(&first.as_str()) || NOT_TYPES.contains(&txt(strip(&kind)).as_str()) {
            continue;
        }
        let mut scope = whole;
        let mut best: Option<usize> = None;
        for b in &bl {
            if b.0 < start && start < b.1 && best.map_or(true, |s| b.1 - b.0 < s) {
                best = Some(b.1 - b.0);
                scope = *b;
            }
        }
        if found.iter().any(|(n, _)| *n == name) {
            put(&mut found, name, None);
            continue;
        }
        put(&mut found, name.clone(), Some(Var { name, kind: joined(&kind), declared: start, scope }));
    }
    found.into_iter().filter_map(|(_, v)| v).collect()
}

fn last_assignment(clean: &[char], name: &[char], start: usize, at: usize) -> Text {
    let n = esc(name);
    let region: &[char] = if start <= at { &clean[start..at] } else { &[] };
    let mut events: Vec<(usize, Text)> = vec![];
    for hit in finditer(&re(&format!(r"(?<![\w.>]){n}\s*=(?!=)")), region, 0, region.len()) {
        let from = start + hit[1].unwrap();
        if let Some(stop) = (from..clean.len()).find(|&i| clean[i] == ';') {
            if stop < at {
                events.push((hit[0].unwrap(), clean[from..stop].to_vec()));
            }
        }
    }
    let upd = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)=|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ));
    for hit in finditer(&upd, region, 0, region.len()) {
        events.push((hit[0].unwrap(), vec![]));
    }
    events.into_iter().max().map(|e| e.1).unwrap_or_default()
}

fn hex_signed(v: i128, upper: bool) -> String {
    let body = if upper { format!("{:X}", v.unsigned_abs()) } else { format!("{:x}", v.unsigned_abs()) };
    if v < 0 { format!("-{body}") } else { body }
}

fn reads_offset(expression: &[char], offset: i128) -> bool {
    let text: Text = expression.iter().filter(|&&c| c != ' ').cloned().collect();
    let mut spellings: Vec<String> = vec![format!("0x{}", hex_signed(offset, true)), format!("0x{}", hex_signed(offset, false)), offset.to_string()];
    spellings.dedup();
    for s in &spellings {
        let e = txt(&escape(&cs(s)));
        if re(&format!(r",{e}\)")).search(&text, 0).is_some() || re(&format!(r"\+{e}\)")).search(&text, 0).is_some() {
            return true;
        }
    }
    if offset == 0 && re(r",0\)|^\*\(").search(&text, 0).is_some() {
        return true;
    }
    rx(&[&cs(&format!(r"(?:->|\.)unk_?{}\b", hex_signed(offset, true)))], IGNORECASE).search(expression, 0).is_some()
}

fn candidates(part: &View, vars: &[Var], args: &[Text], at: usize, slot: usize, setup: Option<&Setup>) -> R<Vec<Text>> {
    let passed: Vec<Text> = args.iter().map(|a| strip(a).to_vec()).collect();
    let offset = offset_of(setup)?;
    let register = ARGREG[slot];
    let copied: Option<Text> = match setup {
        Some((op, args)) if MOVES.contains(&op.as_str()) => {
            re(r"\$\w+\s*,\s*\$([stv]\d)(?:\s*,\s*\$(?:zero|0))?\s*$").match_at(args, 0).map(|m| gt(args, &m, 1).unwrap())
        }
        _ => None,
    };
    let mut ranked: Vec<(u8, Text)> = vec![];
    for v in vars {
        if passed.contains(&v.name) || !(v.scope.0 <= at && at <= v.scope.1) || v.kind.contains(&'[') {
            continue;
        }
        let is_param = v.declared == part.opening;
        let last = last_assignment(&part.clean, &v.name, v.declared.max(part.opening), at);
        if let Some(off) = offset {
            if !last.is_empty() && reads_offset(&last, off) {
                ranked.push((0, v.name.clone()));
            }
        } else if re(&format!(r"_{register}$")).search(&v.name, 0).is_some() && (!last.is_empty() || is_param) {
            ranked.push((1, v.name.clone()));
        } else if let Some(c) = &copied {
            if re(&format!(r"_{}(?:_\d+)?$", txt(c))).search(&v.name, 0).is_some() && (!last.is_empty() || is_param) {
                ranked.push((2, v.name.clone()));
            }
        }
    }
    ranked.sort();
    Ok(ranked.into_iter().map(|(_, n)| n).collect())
}

fn params(text: &[char]) -> Vec<Text> {
    let text = strip(text);
    if text.is_empty() || text == ['v', 'o', 'i', 'd'] {
        return vec![];
    }
    split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect()
}

fn type_only(param: &[char]) -> Text {
    let p = strip(param);
    if let Some(hit) = fullm(&format!(r"(.*?[\s*])({IDENT})"), p) {
        let name = txt(&gt(p, &hit, 2).unwrap());
        if !["int", "char", "short", "long", "float", "double", "void", "signed", "unsigned"].contains(&name.as_str())
            && fullm(r"[su](?:8|16|32|64)|f32|f64", &cs(&name)).is_none()
        {
            return joined(&gt(p, &hit, 1).unwrap());
        }
    }
    joined(param)
}

pub fn definition(callees: &[char], callee: &[char]) -> Option<Vec<Text>> {
    let clean = blank(callees);
    let r = re(&format!(r"(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*{{", esc(callee)));
    let hits = finditer(&r, &clean, 0, clean.len());
    if hits.len() == 1 { Some(params(&gt(&clean, &hits[0], 1).unwrap())) } else { None }
}

pub fn declared_count(header: &[char], callee: &[char]) -> Vec<i64> {
    let clean = blank(header);
    let r = super::pattern_repairs::re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", esc(callee)));
    let mut counts: Vec<i64> = vec![];
    for hit in finditer(&r, &clean, 0, clean.len()) {
        let inner = gt(&clean, &hit, 1).unwrap();
        let c = if inner.windows(3).any(|w| w == ['.', '.', '.']) {
            -1
        } else if !strip(&inner).is_empty() {
            params(&inner).len() as i64
        } else {
            continue;
        };
        if !counts.contains(&c) {
            counts.push(c);
        }
    }
    counts
}

fn only(counts: &[i64], count: usize) -> bool {
    counts.len() == 1 && counts[0] == count as i64
}

/// `_calls`: (start, end) inside the parentheses of each call of `callee` in the body.
fn calls(part: &View, callee: &[char]) -> Vec<(usize, usize)> {
    let region = &part.clean[part.opening + 1..part.end - 1];
    let mut out = vec![];
    for hit in finditer(&re(&format!(r"(?<![\w.>]){}\s*\(", esc(callee))), region, 0, region.len()) {
        let start = part.opening + 1 + hit[1].unwrap();
        if let Some(end) = close_paren(&part.clean, start - 1) {
            out.push((start, end - 1));
        }
    }
    out
}

fn combinations(choices: &[Vec<Text>]) -> Vec<Vec<Text>> {
    let distinct = |p: &Vec<Text>| {
        let mut s = p.clone();
        s.sort();
        s.dedup();
        s.len() == p.len()
    };
    let best: Vec<Text> = choices.iter().map(|c| c[0].clone()).collect();
    let mut out = vec![best.clone()];
    for (k, options) in choices.iter().enumerate() {
        for option in &options[1..] {
            let pick: Vec<Text> = (0..choices.len()).map(|i| if i == k { option.clone() } else { best[i].clone() }).collect();
            if distinct(&pick) && !out.contains(&pick) {
                out.push(pick);
            }
        }
    }
    out.into_iter().filter(|p| distinct(p)).take(LIMIT).collect()
}

fn find_declaration(part: &View, callee: &[char]) -> Option<Hit> {
    let r = super::pattern_repairs::re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", esc(callee)));
    r.search(&part.clean[..part.opening], 0)
}

fn plain_value(expression: &[char], vars: &[Var]) -> bool {
    let text = strip(expression);
    if fullm(r"[\w\s&|^+\-<>()]+", text).is_none() || re(r"\+\+|--|->|\w\s*\(").search(text, 0).is_some() {
        return false;
    }
    let w = re(r"\b\w+\b");
    let digit = re(r"\d");
    w.find_all(text).iter().all(|m| {
        let word = &text[m[0].unwrap()..m[1].unwrap()];
        vars.iter().any(|v| v.name == word) || digit.match_at(word, 0).is_some()
    })
}

#[allow(clippy::too_many_arguments)]
fn every_site(
    source: &[char],
    part: &View,
    vars: &[Var],
    callee: &[char],
    sites: &[(usize, usize)],
    wanted: &[&Regs],
    header: &[char],
    callees: &[char],
) -> R<Option<Text>> {
    if sites.len() < 2 {
        return Ok(None);
    }
    let mut counts: Vec<usize> = wanted.iter().map(|r| count_of(r)).collect();
    counts.sort();
    counts.dedup();
    if counts.len() != 1 {
        return Ok(None);
    }
    let count = counts[0];
    let mut args: Vec<Vec<Text>> = vec![];
    for &(start, stop) in sites {
        let inner = &part.clean[start..stop];
        args.push(if strip(inner).is_empty() { vec![] } else { split_args(inner).into_iter().map(|(a, b)| inner[a..b].to_vec()).collect() });
    }
    let mut short: Vec<usize> = args.iter().map(|a| a.len()).collect();
    short.sort();
    short.dedup();
    if short.len() != 1 || count == 0 || short[0] != count - 1 || count > 4 {
        return Ok(None);
    }
    let register = ARGREG[count - 1];
    if wanted.iter().any(|regs| setup_of(regs, register) != setup_of(wanted[0], register)) {
        return Ok(None);
    }
    let Some(setup) = setup_of(wanted[0], register) else { return Ok(None) };
    if constant(&setup.0, &setup.1)?.is_some() || offset_of(Some(setup))?.is_some() {
        return Ok(None);
    }
    let start = sites[0].0;
    let picks = candidates(part, vars, &args[0], start, count - 1, Some(setup))?;
    if picks.is_empty() {
        return Ok(None);
    }
    let declared_at = vars.iter().find(|v| v.name == picks[0]).unwrap().declared;
    let value = strip(&last_assignment(&part.clean, &picks[0], declared_at.max(part.opening), start)).to_vec();
    if value.is_empty() || !plain_value(&value, vars) {
        return Ok(None);
    }
    if let Some(d) = find_declaration(part, callee) {
        let inner = gt(&part.clean, &d, 1).unwrap();
        if inner.windows(3).any(|w| w == ['.', '.', '.']) || !strip(&inner).is_empty() {
            return Ok(None);
        }
    }
    let header_counts = declared_count(header, callee);
    let matched = definition(callees, callee);
    if (!header_counts.is_empty() && !only(&header_counts, count)) || matched.as_ref().is_some_and(|m| m.len() != count) {
        return Ok(None);
    }
    let mut added: Text = if count > 1 { cs(", ") } else { vec![] };
    added.extend(value);
    let edits: Vec<(usize, usize, Text)> = sites.iter().map(|&(_, stop)| (stop, stop, added.clone())).collect();
    Ok(Some(edit(source, &edits)))
}

fn run(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let sig_re = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name)));
    let head = &part.clean[..part.opening];
    let mut he = head.len();
    while he > 0 && py_isspace(head[he - 1]) {
        he -= 1;
    }
    let head = &head[..he];
    let signature: Vec<Text> = match sig_re.search(head, 0) {
        Some(m) => params(&gt(head, &m, 1).unwrap()),
        None => vec![],
    };
    let vars = variables(&part, &signature);
    let jals = setups(asm);
    let mut targets: Vec<(Text, Vec<&Regs>)> = vec![];
    for (callee, regs) in &jals {
        match targets.iter_mut().find(|(c, _)| c == callee) {
            Some(e) => e.1.push(regs),
            None => targets.push((callee.clone(), vec![regs])),
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (callee, wanted) in &targets {
        if callee == name {
            continue;
        }
        let sites = calls(&part, callee);
        if sites.len() != wanted.len() {
            continue;
        }
        if let Some(every) = every_site(source, &part, &vars, callee, &sites, wanted, header, callees)? {
            if !every.is_empty() && !result.iter().any(|(_, t)| *t == every) {
                result.push((FAMILY.to_string(), every));
            }
        }
        let declaration = find_declaration(&part, callee);
        if let Some(d) = &declaration {
            let inner = gt(&part.clean, d, 1).unwrap();
            if inner.windows(3).any(|w| w == ['.', '.', '.']) {
                continue;
            }
        }
        let declared: Option<Vec<Text>> = match &declaration {
            Some(d) if !strip(&gt(&part.clean, d, 1).unwrap()).is_empty() => Some(params(&gt(&part.clean, d, 1).unwrap())),
            _ => None,
        };
        let matched = definition(callees, callee);
        for (&(start, stop), regs) in sites.iter().zip(wanted.iter()) {
            let inner = &part.clean[start..stop];
            let args: Vec<Text> =
                if strip(inner).is_empty() { vec![] } else { split_args(inner).into_iter().map(|(a, b)| inner[a..b].to_vec()).collect() };
            let count = count_of(regs);
            if !(args.len() < count && count <= 4) {
                continue;
            }
            let mut values: Vec<(String, Option<V>)> = vec![];
            for (reg, (op, a)) in regs.iter() {
                values.push((reg.clone(), constant(op, a)?));
            }
            let value_of = |reg: &str| values.iter().find(|(r, _)| r == reg).and_then(|(_, v)| v.clone());
            if (args.len()..count).all(|k| value_of(ARGREG[k]).is_some()) {
                continue;
            }
            if matched.as_ref().is_some_and(|m| m.len() != count) {
                continue;
            }
            let header_counts = declared_count(header, callee);
            if !header_counts.is_empty() && !only(&header_counts, count) {
                continue;
            }
            if declared.as_ref().is_some_and(|d| d.len() > count) {
                continue;
            }
            let mut choices: Vec<Vec<Text>> = vec![];
            for k in args.len()..count {
                choices.push(match value_of(ARGREG[k]) {
                    Some(v) => vec![number(&v)],
                    None => candidates(&part, &vars, &args, start, k, setup_of(regs, ARGREG[k]))?,
                });
            }
            if choices.iter().any(|c| c.is_empty()) {
                continue;
            }
            for picks in combinations(&choices) {
                let mut added: Text = vec![];
                for (i, pick) in picks.iter().enumerate() {
                    if !args.is_empty() || i > 0 {
                        added.extend(cs(", "));
                    }
                    added.extend_from_slice(pick);
                }
                let mut edits: Vec<(usize, usize, Text)> = vec![(stop, stop, added)];
                if let Some(d) = &declaration {
                    let inner_d = gt(&part.clean, d, 1).unwrap();
                    if declared.is_some() || strip(&inner_d) == ['v', 'o', 'i', 'd'] {
                        let mut ps: Vec<Text> = match &matched {
                            Some(m) => m.iter().map(|p| type_only(p)).collect(),
                            None => {
                                let mut v: Vec<Text> = declared.clone().unwrap_or_default().iter().map(|p| type_only(p)).collect();
                                for pick in &picks {
                                    v.push(vars.iter().find(|x| x.name == *pick).map_or(cs("s32"), |x| x.kind.clone()));
                                }
                                v
                            }
                        };
                        if ps.len() != count {
                            continue;
                        }
                        let mut joined_ps: Text = vec![];
                        for (i, p) in ps.drain(..).enumerate() {
                            if i > 0 {
                                joined_ps.extend(cs(", "));
                            }
                            joined_ps.extend(p);
                        }
                        edits.push((d[2].unwrap(), d[3].unwrap(), joined_ps));
                    }
                }
                let text = edit(source, &edits);
                if text != source && !result.iter().any(|(_, t)| *t == text) {
                    result.push((FAMILY.to_string(), text));
                }
            }
        }
    }
    Ok(result)
}

/// `variants(source, name, asm, header='', callees='')`; `None` is `ni` (Python raises).
/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = unguarded(source, name, asm, header, callees)?;
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    Some(out)
}

fn unguarded(source: &[char], name: &[char], asm: &[char], header: &[char], callees: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, asm, header, callees).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "missing_call_argument_local.variants" => {
            let ffi = a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"));
            if a.len() < 3 || a[..3].contains(&"none") || (ffi && !a.iter().all(|s| s.starts_with("u:") || *s == "-")) {
                return Some("ni".into());
            }
            let get = |k: usize| a.get(k).map(|x| text(x)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &get(3), &get(4))?;
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod setup_tests {
    use super::*;

    #[test]
    fn shifts_count_a_branch_keeps_the_state_and_a_scratch_copy_does_not_count() {
        let listing = "addu $a3, $a0, $zero\nsll $a2, $a2, 16\nsra $a2, $v0, 16\nbnez $a2, .L1\naddu $v1, $a0, $zero\njal func_1\nnop\nj .L2\nnop\naddu $a0, $v1, $zero\nsll $a1, $a3, 16\njal func_2\nsra $a1, $a1, 16\n";
        let found = setups(&cs(listing));
        let second: Vec<&str> = found[1].1.iter().map(|(n, _)| n.as_str()).collect();
        assert!(second.contains(&"a2") && second.contains(&"a1") && second.contains(&"a0") && !second.contains(&"a3"), "{second:?}");
    }
}
