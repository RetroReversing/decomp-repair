//! loaded_call_argument.py: a trailing argument m2c dropped that the target loads from memory beside another argument's load.
//! Domain: assembly with a non-ASCII character is left to Python (`ni`: `int()` accepts other scripts' digits, `repr` quoting differs),
//! as is a number beyond `i128`. `_calls` is `integer_repair_support::calls`, `_declared_count` is
//! `missing_call_argument_local::declared_count`.
use super::csource::splitlines;
use super::integer_repair_support::{calls, edit, split_args, view};
use super::missing_call_argument_local::declared_count;
use super::pattern_repairs::{close_paren, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

pub const FAMILY: &str = "loaded_call_argument";
const LIMIT: usize = 4;
const ARGREG: [&str; 4] = ["a0", "a1", "a2", "a3"];
const SAVED: [&str; 13] = ["s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "fp", "gp", "sp", "zero"];
const NO_WRITE: [&str; 14] = ["sb", "sh", "sw", "sd", "swl", "swr", "swc1", "sdc1", "mult", "multu", "div", "divu", "mtc1", "nop"];

fn type_of(op: &str) -> Option<&'static str> {
    Some(match op {
        "lw" => "s32",
        "lh" => "s16",
        "lhu" => "u16",
        "lb" => "s8",
        "lbu" => "u8",
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Const(i128),
    High(String),
    Symbol(String),
    Add(Box<Val>, Box<Val>),
    Shift(Box<Val>, i128),
    Load(String, Box<Val>, i128),
    Entry(String),
    Unknown(usize),
}

fn py_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c)
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn repr(v: &Val) -> String {
    match v {
        Val::Const(n) => format!("('const', {n})"),
        Val::High(s) => format!("('high', {})", py_str(s)),
        Val::Symbol(s) => format!("('symbol', {})", py_str(s)),
        Val::Add(a, b) => format!("('add', {}, {})", repr(a), repr(b)),
        Val::Shift(a, n) => format!("('shift', {}, {n})", repr(a)),
        Val::Load(op, c, o) => format!("('load', {}, {}, {o})", py_str(op), repr(c)),
        Val::Entry(s) => format!("('entry', {})", py_str(s)),
        Val::Unknown(i) => format!("('unknown', {i})"),
    }
}

/// `int(text, 0)` for ASCII text: `Ok(None)` is the `ValueError`; `Err` a value beyond `i128`.
fn number(t: &str) -> R<Option<i128>> {
    let s = t.trim_matches(|c: char| py_isspace(c));
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let lower = rest.to_ascii_lowercase();
    let (radix, digits, prefixed) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d.to_string(), true)
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d.to_string(), true)
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d.to_string(), true)
    } else {
        (10, lower.clone(), false)
    };
    let d = if prefixed { digits.strip_prefix('_').unwrap_or(&digits).to_string() } else { digits };
    if d.is_empty() || d.starts_with('_') || d.ends_with('_') || d.contains("__") {
        return Ok(None);
    }
    let plain: String = d.chars().filter(|&c| c != '_').collect();
    if plain.is_empty() || !plain.chars().all(|c| c.is_digit(radix)) {
        return Ok(None);
    }
    if radix == 10 && plain.len() > 1 && plain.starts_with('0') && plain.chars().any(|c| c != '0') {
        return Ok(None);
    }
    let v = i128::from_str_radix(&plain, radix).map_err(|_| ())?;
    Ok(Some(if neg { -v } else { v }))
}

fn split(v: &Val) -> (Val, i128) {
    if let Val::Add(a, b) = v {
        for (part, other) in [(a, b), (b, a)] {
            if let Val::Const(n) = **part {
                let (core, offset) = split(other);
                return (core, offset + n);
            }
        }
    }
    (v.clone(), 0)
}

fn add(l: Val, r: Val) -> Val {
    if repr(&l) <= repr(&r) {
        Val::Add(Box::new(l), Box::new(r))
    } else {
        Val::Add(Box::new(r), Box::new(l))
    }
}

type Registers = Vec<(String, Val)>;

fn get<'a>(r: &'a Registers, name: &str) -> Option<&'a Val> {
    r.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}
fn put(r: &mut Registers, name: &str, v: Val) {
    if let Some(slot) = r.iter_mut().find(|(k, _)| k == name) {
        slot.1 = v;
    } else {
        r.push((name.to_string(), v));
    }
}
fn read(registers: &Registers, text: &str) -> Val {
    let name = text.trim_start_matches('$');
    if name == "zero" || name == "0" {
        Val::Const(0)
    } else {
        get(registers, name).cloned().unwrap_or_else(|| Val::Entry(name.to_string()))
    }
}

fn paren_inner(s: &str, prefix: &str) -> Option<String> {
    // `^PREFIX\((.*)\)$`
    let r = s.strip_prefix(prefix)?.strip_prefix('(')?;
    r.strip_suffix(')').map(|x| x.to_string())
}

fn value(op: &str, args: &[String], registers: &Registers, unknown: Val) -> R<Val> {
    Ok(match (op, args.len()) {
        ("lui", 2) => {
            let hit = paren_inner(&args[1], "%hi");
            let n = number(&args[1])?;
            match (hit, n) {
                (Some(h), _) => Val::High(h),
                (None, Some(n)) => Val::Const(n.checked_mul(1 << 16).ok_or(())?),
                _ => unknown,
            }
        }
        (op, 2) if type_of(op).is_some() => {
            let re_mem = re(r"^(%lo\([^)]*\)|-?(?:0x[0-9A-Fa-f]+|\d+))?\(\$(\w+)\)$");
            let a: Text = args[1].chars().collect();
            let Some(m) = re_mem.match_at(&a, 0) else { return Ok(unknown) };
            let offset_text: String = m[2].map_or(String::new(), |s| a[s..m[3].unwrap()].iter().collect());
            let base_name: String = a[m[4].unwrap()..m[5].unwrap()].iter().collect();
            let low = paren_inner(&offset_text, "%lo");
            let base = read(registers, &base_name);
            let (core, offset);
            if let Some(low) = low {
                let high = Val::High(low.clone());
                let mut address = Val::Symbol(low.clone());
                if base != high {
                    match &base {
                        Val::Add(l, r) if **l == high || **r == high => {
                            address = add(address, if **l == high { (**r).clone() } else { (**l).clone() });
                        }
                        _ => return Ok(unknown),
                    }
                }
                (core, offset) = split(&address);
            } else {
                let (c, mut o) = split(&base);
                let n = number(if offset_text.is_empty() { "0" } else { &offset_text })?.unwrap_or(0);
                o += n;
                (core, offset) = (c, o);
            }
            Val::Load(op.to_string(), Box::new(core), offset)
        }
        ("addiu", 3) => {
            if let Some(low) = paren_inner(&args[2], "%lo") {
                return Ok(if read(registers, &args[1]) == Val::High(low.clone()) { Val::Symbol(low) } else { unknown });
            }
            let Some(n) = number(&args[2])? else { return Ok(unknown) };
            let base = read(registers, &args[1]);
            match base {
                Val::Const(b) => Val::Const(b.checked_add(n).ok_or(())?),
                b => add(b, Val::Const(n)),
            }
        }
        ("sll", 3) => match number(&args[2])? {
            Some(n) => Val::Shift(Box::new(read(registers, &args[1])), n),
            None => unknown,
        },
        ("move", 2) => read(registers, &args[1]),
        ("addu" | "or" | "daddu", 3) => {
            let (l, r) = (read(registers, &args[1]), read(registers, &args[2]));
            if r == Val::Const(0) {
                l
            } else if l == Val::Const(0) {
                r
            } else if op != "or" {
                add(l, r)
            } else {
                unknown
            }
        }
        _ => unknown,
    })
}

type Loads = Vec<(usize, Val)>;

fn names_in(text: &str) -> Vec<String> {
    let t: Text = text.chars().collect();
    re(r"\$(\w+)").find_all(&t).iter().map(|m| t[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect()
}

fn calls_loads(asm: &[char]) -> R<Vec<(String, Loads)>> {
    let line_rx = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n#]*)");
    let label_rx = re(r"^\s*(?:glabel\s+\S+|[.\w$]+:)\s*$");
    let mut registers: Registers = vec![];
    let mut fresh: Vec<String> = vec![];
    let mut result = vec![];
    let mut pending: Option<Option<String>> = None; // Some(Some(callee)) = call, Some(None) = jump
    for (index, line) in splitlines(asm).iter().enumerate() {
        if label_rx.match_at(line, 0).is_some() {
            registers.clear();
            fresh.clear();
            continue;
        }
        let Some(hit) = line_rx.match_at(line, 0) else { continue };
        let stripped = super::csource::strip(line);
        if ['.'].iter().any(|&c| stripped.first() == Some(&c)) || stripped.starts_with(&cs("nonmatching")) || stripped.starts_with(&cs("endlabel")) {
            continue;
        }
        let op: String = line[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
        let rest: String = line[hit[4].unwrap()..hit[5].unwrap()].iter().collect();
        let args: Vec<String> = rest.split(',').map(|a| a.trim_matches(|c: char| py_isspace(c)).to_string()).filter(|a| !a.is_empty()).collect();
        let mut transfer: Option<Option<String>> = None;
        if op == "jal" && !args.is_empty() {
            transfer = Some(Some(args[0].clone()));
        } else if ["j", "jr", "b"].contains(&op.as_str()) {
            transfer = Some(None);
        } else if !(op.starts_with('b') || op.starts_with('j')) {
            let written = if !args.is_empty() && args[0].starts_with('$') && !NO_WRITE.contains(&op.as_str()) {
                Some(args[0].trim_start_matches('$').to_string())
            } else {
                None
            };
            for text in &args[if written.is_some() { 1 } else { 0 }..] {
                for n in names_in(text) {
                    fresh.retain(|f| *f != n);
                }
            }
            if let Some(w) = written {
                let v = value(&op, &args, &registers, Val::Unknown(index))?;
                put(&mut registers, &w, v);
                if !fresh.contains(&w) {
                    fresh.push(w);
                }
            }
        } else {
            for text in &args {
                for n in names_in(text) {
                    fresh.retain(|f| *f != n);
                }
            }
        }
        if let Some(p) = pending.take() {
            match p {
                Some(callee) => {
                    let mut loads: Loads = vec![];
                    for (k, reg) in ARGREG.iter().enumerate() {
                        if fresh.iter().any(|f| f == reg) {
                            if let Some(v @ Val::Load(..)) = get(&registers, reg) {
                                loads.push((k, v.clone()));
                            }
                        }
                    }
                    result.push((callee, loads));
                    registers.retain(|(r, _)| SAVED.contains(&r.as_str()));
                    fresh.clear();
                }
                None => {
                    registers.clear();
                    fresh.clear();
                }
            }
        }
        pending = Some(transfer).filter(|t| t.is_some()).map(|t| t.unwrap());
    }
    Ok(result)
}

fn anchor(text: &[char]) -> R<Option<(Text, i128)>> {
    let text = super::csource::strip(text);
    let cast = re(r"^\*\s*\(\s*[\w ]+?\*\s*\)\s*(?=\()").match_at(text, 0);
    let (expression, offset): (Text, i128);
    if let Some(c) = cast {
        let end = c[1].unwrap();
        if close_paren(text, end) != Some(text.len()) {
            return Ok(None);
        }
        expression = text[end + 1..text.len() - 1].to_vec();
        offset = 0;
    } else {
        let Some(f) = re(r"^M2C_FIELD\s*\(").match_at(text, 0) else { return Ok(None) };
        let fe = f[1].unwrap();
        if close_paren(text, fe - 1) != Some(text.len()) {
            return Ok(None);
        }
        let inner = &text[fe..text.len() - 1];
        let parts: Vec<Text> = split_args(inner).iter().map(|&(a, b)| super::csource::strip(&inner[a..b]).to_vec()).collect();
        if parts.len() != 3 {
            return Ok(None);
        }
        let Some(n) = number(&parts[2].iter().collect::<String>())? else { return Ok(None) };
        expression = parts[0].clone();
        offset = n;
    }
    let bad = re(r"\+\+|--|(?<![=!<>])=(?!=)|(?!(?:s|u)(?:8|16|32)\b)\b[A-Za-z_]\w*\s*\(");
    if bad.search(&expression, 0).is_some() {
        return Ok(None);
    }
    Ok(Some((super::csource::strip(&expression).to_vec(), offset)))
}

fn read_c(anchors: &[(Text, Val, i128)], load: &Val) -> Option<Text> {
    let Val::Load(op, core, offset) = load else { return None };
    for (expression, anchored, base) in anchors {
        if anchored != &**core {
            continue;
        }
        let delta = offset - base;
        let e: String = expression.iter().collect();
        let address = if delta == 0 { e } else { format!("(u8 *)({e}) {} {:#x}", if delta > 0 { "+" } else { "-" }, delta.abs()) };
        return Some(cs(&format!("*({} *)({address})", type_of(op)?)));
    }
    None
}

/// `variants(source, name, asm=None, header='')`. `None`: out of the stated domain or Python would raise.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let part = view(source, name);
    let Some(part) = part.filter(|_| !asm.is_empty()) else { return Some(vec![]) };
    if !asm.is_ascii_text() {
        return None;
    }
    let mut targets: Vec<(String, Vec<Loads>)> = vec![];
    for (callee, loads) in calls_loads(asm).ok()? {
        match targets.iter_mut().find(|(c, _)| *c == callee) {
            Some(t) => t.1.push(loads),
            None => targets.push((callee, vec![loads])),
        }
    }
    let mut sites: Vec<(usize, usize, String, Vec<Text>, Loads)> = vec![];
    let mut anchors: Vec<(Text, Val, i128)> = vec![];
    for (callee, wanted) in &targets {
        let callee_t = cs(callee);
        let spans = calls(&part, &callee_t);
        if callee_t == name || spans.len() != wanted.len() {
            continue;
        }
        for (&(start, stop), loads) in spans.iter().zip(wanted) {
            let inner = slice(source, start, stop);
            let args: Vec<Text> = if super::csource::strip(inner).is_empty() { vec![] } else { split_args(inner).iter().map(|&(a, b)| inner[a..b].to_vec()).collect() };
            sites.push((start, stop, callee.clone(), args.clone(), loads.clone()));
            for (k, text) in args.iter().enumerate() {
                if let Some((e, o)) = anchor(text).ok()? {
                    if let Some((_, load)) = loads.iter().find(|(i, _)| *i == k) {
                        let Val::Load(_, core, off) = load else { continue };
                        anchors.push((e, (**core).clone(), off - o));
                    }
                }
            }
        }
    }
    sites.sort_by_key(|s| s.0);
    let mut changes: Vec<(usize, String, Text, usize)> = vec![];
    for (_, stop, callee, args, loads) in &sites {
        let mut added: Vec<Text> = vec![];
        while let Some((_, load)) = loads.iter().find(|(i, _)| *i == args.len() + added.len()) {
            match read_c(&anchors, load) {
                Some(t) => added.push(t),
                None => break,
            }
        }
        if !added.is_empty() {
            let count = args.len() + added.len();
            if declared_count(header, &cs(callee)).iter().any(|&c| c != count as i64) {
                continue;
            }
            let mut text = if args.is_empty() { vec![] } else { cs(", ") };
            text.extend(added.join(&cs(", ")[..]));
            changes.push((*stop, callee.clone(), text, count));
        }
    }
    let mut groups: Vec<Vec<&(usize, String, Text, usize)>> = changes.iter().take(LIMIT).map(|c| vec![c]).collect();
    if changes.len() > 1 {
        groups.insert(0, changes.iter().collect());
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for group in groups {
        let mut edits: Vec<(usize, usize, Text)> = group.iter().map(|c| (c.0, c.0, c.2.clone())).collect();
        let mut pairs: Vec<(&String, usize)> = vec![];
        for c in &group {
            if !pairs.contains(&(&c.1, c.3)) {
                pairs.push((&c.1, c.3));
            }
        }
        for (callee, count) in pairs {
            let rx: Regex = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", escape(&cs(callee)).iter().collect::<String>()));
            let before = slice(&part.clean, 0, part.opening);
            let Some(d) = rx.search(before, 0) else { continue };
            let (ds, de) = (d[2].unwrap(), d[3].unwrap());
            let inner = &before[ds..de];
            if super::csource::strip(inner).is_empty() || inner.windows(3).any(|w| w == ['.', '.', '.']) {
                continue;
            }
            let mut params: Vec<Text> = if super::csource::strip(inner) == cs("void") { vec![] } else { inner.split(|&c| c == ',').map(|p| p.to_vec()).collect() };
            if params.len() < count {
                let filler = if params.is_empty() { cs("s32") } else { cs(" s32") };
                while params.len() < count {
                    params.push(filler.clone());
                }
                edits.push((ds, de, params.join(&',')));
            }
        }
        let text = edit(source, &edits);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

trait AsciiText {
    fn is_ascii_text(&self) -> bool;
}
impl AsciiText for [char] {
    fn is_ascii_text(&self) -> bool {
        self.iter().all(|c| c.is_ascii())
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let t = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "loaded_call_argument.variants" => {
            let header = a.get(3).map_or(vec![], |h| t(h));
            Some(variants(&text(a[0]), &text(a[1]), &t(a[2]), &header).map_or("ni".into(), |v| list(&v, |(f, x)| tuple(&[s(f), s(x)]))))
        }
        _ => None,
    }
}
