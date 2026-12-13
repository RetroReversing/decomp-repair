//! stack_unpack_loop_repairs.py: m2c's pointer-walk unpacker, written back as the indexed loop over stack arrays it came
//! from. Complete; a literal the Python's `int(x, 0)` rejects (a decimal with a leading zero) or one beyond 128 bits hands
//! the case back, as does source or assembly holding a non-ASCII digit (the engine's `\d` is ASCII).
use super::csource::{blank, find, splitlines, sub_with};
use super::pattern_repairs::{close, finditer, group, re, re_m};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `FAMILY`.
pub const FAMILY: &str = "stack_unpack_loop";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

/// The Python raises (or the value exceeds the port): hand the case back.
#[derive(Debug)]
pub struct Raises;
type R<T> = Result<T, Raises>;

fn size_of_type(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned long" | "long" => 4,
        _ => return None,
    })
}

fn pat(p: &str) -> String {
    p.replace("@I", ID).replace("@N", NUM)
}

fn pre(p: &str) -> Regex {
    re(&pat(p))
}

fn prem(p: &str) -> Regex {
    re_m(&pat(p))
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!("(?:{})\\Z", pat(p))).match_at(t, 0)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn gt<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn g<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    group(t, m, n)
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

/// `int(text, 0)` with an optional leading `-`.
fn pyint0(t: &[char]) -> R<i128> {
    let (neg, digits) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match int0(digits) {
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(if neg { -(v as i128) } else { v as i128 }),
        _ => Err(Raises),
    }
}

fn hex_of(t: &[char]) -> R<i128> {
    i128::from_str_radix(&st(t), 16).map_err(|_| Raises)
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn split_on(t: &[char], sep: char) -> Vec<Text> {
    t.split(|&c| c == sep).map(|p| p.to_vec()).collect()
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

fn blank_line(l: &[char]) -> bool {
    l.iter().all(|&c| py_isspace(c))
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    if from.is_empty() {
        return t.to_vec();
    }
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `_frame(asm)`.
fn frame(asm: &[char]) -> R<Option<i128>> {
    let m = re(r"addiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)").search(asm, 0);
    match m {
        Some(m) => Ok(Some(pyint0(g(asm, &m, 1))?)),
        None => Ok(None),
    }
}

/// `call_arguments(asm, params)`: the stack arguments of the function's one call, as C expressions (`&sp48`, a parameter
/// name), from the target's stores to its argument slots; `None` when there are none (or they are not contiguous).
pub fn call_arguments(asm: &[char], params: &[Text]) -> R<Option<Vec<Text>>> {
    let Some(frame) = frame(asm)? else { return Ok(None) };
    let comment = re(r"/\*.*?\*/");
    let lines: Vec<Text> = splitlines(asm).into_iter().map(|l| strip(&sub_with(&comment, l, |_, _| vec![])).to_vec()).collect();
    let mut out: BTreeMap<i128, Text> = BTreeMap::new();
    let mut value: BTreeMap<Text, Option<Text>> = BTreeMap::new();
    let mut called = false;
    let (addiu, lw, sw, jal) = (
        re(r"addiu\s+(\$\w+)\s*,\s*\$sp\s*,\s*(0x[0-9a-fA-F]+|\d+)\Z"),
        re(r"lw\s+(\$\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)\Z"),
        re(r"sw\s+(\$\w+)\s*,\s*(0x[0-9a-fA-F]+|\d+)\(\$sp\)\Z"),
        re(r"jal\b"),
    );
    for line in &lines {
        if let Some(m) = addiu.match_at(line, 0) {
            let v = pyint0(g(line, &m, 2))?;
            value.insert(g(line, &m, 1).to_vec(), Some(cs(&format!("&sp{:X}", v))));
        }
        if let Some(m) = lw.match_at(line, 0) {
            let slot = pyint0(g(line, &m, 2))? - frame;
            let v = if slot.rem_euclid(4) == 0 && 0 <= slot.div_euclid(4) && (slot.div_euclid(4) as usize) < params.len() {
                Some(params[slot.div_euclid(4) as usize].clone())
            } else {
                None
            };
            value.insert(g(line, &m, 1).to_vec(), v);
        }
        if let Some(m) = sw.match_at(line, 0) {
            let off = pyint0(g(line, &m, 2))?;
            if (0x10..0x30).contains(&off) {
                if let Some(Some(v)) = value.get(g(line, &m, 1)) {
                    if !v.is_empty() {
                        out.insert((off - 0x10).div_euclid(4) + 4, v.clone());
                    }
                }
            }
        }
        if jal.match_at(line, 0).is_some() {
            called = true;
        } else if called {
            break;
        }
    }
    let keys: Vec<i128> = out.keys().copied().collect();
    if !out.is_empty() && keys == (4..4 + out.len() as i128).collect::<Vec<_>>() {
        Ok(Some(keys.iter().map(|k| out[k].clone()).collect()))
    } else {
        Ok(None)
    }
}

/// Python `s[a:b]` for possibly negative `a`, `b`.
fn pyslice(t: &[char], a: isize, b: isize) -> &[char] {
    let n = t.len() as isize;
    let fix = |v: isize| if v < 0 { (v + n).max(0) } else { v.min(n) };
    let (a, b) = (fix(a), fix(b));
    if a >= b { &t[0..0] } else { &t[a as usize..b as usize] }
}

fn find_char(t: &[char], c: char) -> isize {
    t.iter().position(|&x| x == c).map_or(-1, |p| p as isize)
}

/// `_swap_or(statement)`: `x = (cast)((A) | (B));` with A and B swapped.
fn swap_or(statement: &[char]) -> Text {
    let (mut depth, mut best): (i64, Option<(i64, usize)>) = (0, None);
    let equals = find_char(statement, '=');
    for (k, &ch) in statement.iter().enumerate() {
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if ch == '|'
            && pyslice(statement, k as isize - 1, k as isize + 1) != ['|', '|']
            && pyslice(statement, k as isize, k as isize + 2) != ['|', '|']
            && equals < k as isize
            && best.map_or(true, |b| depth < b.0)
        {
            best = Some((depth, k));
        }
    }
    let Some((_, k)) = best else { return statement.to_vec() };
    let k = k as isize;
    let (mut left, mut level) = (k, 0);
    while left > equals {
        left -= 1;
        if left == equals {
            break;
        }
        let c = statement[left as usize];
        if c == ')' || c == ']' {
            level += 1;
        } else if c == '(' || c == '[' {
            if level == 0 {
                break;
            }
            level -= 1;
        }
    }
    let (mut right, mut level) = (k, 0);
    while right < statement.len() as isize - 1 {
        right += 1;
        let c = statement[right as usize];
        if c == '(' || c == '[' {
            level += 1;
        } else if c == ')' || c == ']' {
            if level == 0 {
                break;
            }
            level -= 1;
        } else if c == ';' && level == 0 {
            break;
        }
    }
    let a = strip(pyslice(statement, left + 1, k)).to_vec();
    let b = strip(pyslice(statement, k + 1, right)).to_vec();
    if a.is_empty() || b.is_empty() {
        return statement.to_vec();
    }
    join(&[pyslice(statement, 0, left + 1), &b, &cs(" | "), &a, pyslice(statement, right, statement.len() as isize)])
}

/// `_inline_temps(lines, scalars)`: fold a temporary assigned once and read once into its reader.
fn inline_temps(lines: &[Text], scalars: &[Text]) -> Vec<Text> {
    let mut lines: Vec<Text> = lines.to_vec();
    for name in scalars {
        let n = esc(name);
        let set_re = pre(&format!(r"\s*{n}\s*=[^=]"));
        let use_re = pre(&format!(r"\b{n}\b"));
        let sets: Vec<usize> = (0..lines.len()).filter(|&i| set_re.match_at(&lines[i], 0).is_some()).collect();
        let uses: Vec<usize> = (0..lines.len()).filter(|&i| use_re.search(&lines[i], 0).is_some() && !sets.contains(&i)).collect();
        if sets.len() != 1 || uses.len() != 1 || uses[0] < sets[0] {
            continue;
        }
        let Some(value) = pre(&format!(r"\s*{n}\s*=\s*(.*?);\s*$")).match_at(&lines[sets[0]], 0) else { continue };
        let v = g(&lines[sets[0]], &value, 1).to_vec();
        if v.iter().any(|&c| c == '=' || c == ';') {
            continue;
        }
        let replacement = join(&[&cs("("), &v, &cs(")")]);
        lines[uses[0]] = sub_with(&use_re, &lines[uses[0]].clone(), |_, _| replacement.clone());
        lines[sets[0]] = vec![];
    }
    lines.into_iter().filter(|l| !blank_line(l)).collect()
}

/// `_sorted_runs(lines)`: stores to one array's consecutive elements in ascending index order.
fn sorted_runs(lines: &[Text]) -> Vec<Text> {
    let key = re(r"^\s*\(?\s*(sp[0-9A-F]+)\[i(?:\*\d+)?(?:\+(\d+))?\]");
    let parts = |l: &Text| -> Option<(Text, Text)> {
        key.match_at(l, 0).map(|m| (g(l, &m, 1).to_vec(), gt(l, &m, 2).map(|x| x.to_vec()).unwrap_or_default()))
    };
    let num_key = |s: &Text| -> (usize, Text) {
        let t: Text = s.iter().copied().skip_while(|&c| c == '0').collect();
        (t.len(), t)
    };
    let mut out: Vec<Text> = vec![];
    let mut run: Vec<Text> = vec![];
    let flush = |out: &mut Vec<Text>, run: &mut Vec<Text>| {
        let names: BTreeSet<Text> = run.iter().map(|l| parts(l).unwrap().0).collect();
        if names.len() == 1 {
            run.sort_by_key(|l| num_key(&parts(l).unwrap().1));
        }
        out.append(run);
    };
    for line in lines {
        let m = parts(line);
        match m {
            Some((name, _)) if run.is_empty() || parts(run.last().unwrap()).unwrap().0 == name => run.push(line.clone()),
            other => {
                flush(&mut out, &mut run);
                if other.is_some() {
                    run.push(line.clone());
                } else {
                    out.push(line.clone());
                }
            }
        }
    }
    flush(&mut out, &mut run);
    out
}

fn field_re() -> Regex {
    pre(r"\bM2C_FIELD\(\s*(@I)\s*,\s*(@I)\s*\*\s*,\s*(@N)\s*\)")
}

fn printed_re() -> Regex {
    pre(r"\*\(\(\s*(@I(?:\s+@I)?)\s*\*\)\s*\(\s*\(\s*\(char\s*\*\)\s*(@I)\s*\)\s*\+\s*(?:\(\s*(@N)\s*\)|(@N))\s*\)\s*\)")
}

fn grown_re() -> Regex {
    pre(r"\b(@I)\s*=\s*\1\s*\+\s*(@N)\s*;")
}

fn braced_goto_re() -> Regex {
    pre(r"\bif\s*\(\s*(@I)\s*!=\s*\(?\s*&\s*(sp[0-9A-F]+)\s*\)?\s*\)\s*\{\s*goto\s+(@I)\s*;\s*\}")
}

fn home_re() -> Regex {
    prem(r"^[ \t]*int[ \t]*\*[ \t]*(__repair_home\d+)[ \t]*=[ \t]*&[ \t]*(@I)[ \t]*;[ \t]*\n")
}

fn decl_re() -> Regex {
    re_m(r"^[ \t]*(?:register[ \t]+)?([A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)?)[ \t]+(sp([0-9A-F]+))[ \t]*;[ \t]*\n")
}

/// `normalized(source)`: the spellings the readers know, from the dialects the search writes.
pub fn normalized(source: &[char]) -> Text {
    let s = sub_with(&field_re(), source, |t, m| join(&[&cs("(*("), g(t, m, 2), &cs(" *)((char *)("), g(t, m, 1), &cs(") + "), g(t, m, 3), &cs("))")]));
    let s = sub_with(&printed_re(), &s, |t, m| {
        let off = gt(t, m, 3).filter(|x| !x.is_empty()).unwrap_or_else(|| gt(t, m, 4).unwrap_or(&[]));
        join(&[&cs("*("), g(t, m, 1), &cs(" *)((char *)("), g(t, m, 2), &cs(") + "), off, &cs(")")])
    });
    let s = sub_with(&grown_re(), &s, |t, m| join(&[g(t, m, 1), &cs(" += "), g(t, m, 2), &cs(";")]));
    let s = sub_with(&braced_goto_re(), &s, |t, m| join(&[&cs("if ("), g(t, m, 1), &cs(" != &"), g(t, m, 2), &cs(") goto "), g(t, m, 3), &cs(";")]));
    let label = re_m(&format!(r"^([ \t]*{ID}:)[ \t]*\n[ \t]*\{{"));
    sub_with(&label, &s, |t, m| join(&[g(t, m, 1), &cs(" {")]))
}

/// `without_homes(source)`: the draft with the argument home-slot pointers undone.
pub fn without_homes(source: &[char]) -> Text {
    let homes = home_re();
    let mut names: Vec<(Text, Text)> = vec![];
    for m in homes.find_all(source) {
        let (h, a) = (g(source, &m, 1).to_vec(), g(source, &m, 2).to_vec());
        match names.iter_mut().find(|(k, _)| *k == h) {
            Some(e) => e.1 = a,
            None => names.push((h, a)),
        }
    }
    let mut out = sub_with(&homes, source, |_, _| vec![]);
    for (home, arg) in names {
        let h = esc(&home);
        let r = re(&format!(r"\(\s*\*\s*{h}\s*\)|\*\s*{h}\b"));
        out = sub_with(&r, &out, |_, _| arg.clone());
    }
    out
}

/// `variants(source, name, asm='')`: the loop written back as indexed stores over stack arrays, with the operands of `|`
/// as written and swapped.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    if home_re().search(source, 0).is_some() {
        let plain = variants(&without_homes(source), name, asm)?;
        if !plain.is_empty() {
            return Ok(plain);
        }
    }
    inner_variants(source, name, asm)
}

#[derive(Clone, Debug, PartialEq)]
enum Base {
    Obj(i128),
    Arg(Text),
}

fn inner_variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let none: R<Vec<(String, Text)>> = Ok(vec![]);
    let source = normalized(source);
    let Some(span) = find(&source, name) else { return none };
    let clean = blank(&source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&k| clean[k] == '{') else { return none };
    let Some(end) = close(&clean, opening, '{', '}') else { return none };
    let head = sl(&clean, span.0, opening);
    let Some(signature) = re(&format!(r"\b{}\s*\(([^()]*)\)\s*$", esc(name))).search(head, 0) else { return none };
    let params: Vec<Text> = split_on(g(head, &signature, 1), ',')
        .into_iter()
        .filter(|p| !blank_line(p))
        .map(|p| {
            let squashed = sub_with(&re(r"\s+"), &p, |_, _| vec![' ']);
            strip(&squashed).to_vec()
        })
        .collect();
    let tail_id = pre(r"(@I)\s*$");
    let names: Vec<Text> = params.iter().map(|p| tail_id.search(p, 0).map(|m| g(p, &m, 1).to_vec()).unwrap_or_default()).collect();
    let body = sl(&source, opening + 1, end - 1).to_vec();
    let cbody = sl(&clean, opening + 1, end - 1).to_vec();
    // the loop
    let mut found: Option<(usize, usize, usize, usize, Text, Text)> = None;
    let labelled = prem(r"^[ \t]*(@I):[ \t]*\{");
    for m in labelled.find_all(&cbody) {
        let Some(stop) = close(&cbody, m[1].unwrap() - 1, '{', '}') else { continue };
        let tail = pre(&format!(r"\s*if\s*\(\s*(@I)\s*!=\s*&\s*(sp[0-9A-F]+)\s*\)\s*goto\s+{}\s*;", esc(g(&cbody, &m, 1)))).match_at(&cbody[stop..], 0);
        if let Some(t) = tail {
            let rest = &cbody[stop..];
            found = Some((m[0].unwrap(), m[1].unwrap(), stop, stop + t[1].unwrap(), g(rest, &t, 1).to_vec(), g(rest, &t, 2).to_vec()));
            break;
        }
    }
    if found.is_none() {
        for m in pre(r"\bdo\s*\{").find_all(&cbody) {
            let Some(stop) = close(&cbody, m[1].unwrap() - 1, '{', '}') else { continue };
            let rest = &cbody[stop..];
            let tail = pre(r"\s*while\s*\(\s*(@I)\s*!=\s*&\s*(sp[0-9A-F]+)\s*\)\s*;").match_at(rest, 0);
            if let Some(t) = tail {
                found = Some((m[0].unwrap(), m[1].unwrap(), stop, stop + t[1].unwrap(), g(rest, &t, 1).to_vec(), g(rest, &t, 2).to_vec()));
                break;
            }
        }
    }
    let Some((start, inner_start, inner_end, loop_end, test_var, test_obj)) = found else { return none };
    let inner = sl(&body, inner_start, inner_end - 1).to_vec();
    let before = sl(&body, 0, start).to_vec();
    if re(r"\b(?:continue|break|goto|return)\b").search(sl(&cbody, inner_start, inner_end), 0).is_some() {
        return none;
    }
    // each cursor: its step
    let mut steps: BTreeMap<Text, (i128, usize)> = BTreeMap::new();
    let lines: Vec<Text> = split_on(&inner, '\n');
    let step_re = format!(r"\s*(@I)\s*\+=\s*(@N)\s*;\s*");
    for (number, line) in lines.iter().enumerate() {
        if let Some(m) = fm(&step_re, line) {
            let key = g(line, &m, 1).to_vec();
            if !steps.contains_key(&key) {
                let v = pyint0(g(line, &m, 2))?;
                steps.insert(key, (v, number));
            }
        }
    }
    let mut bases: BTreeMap<Text, Base> = BTreeMap::new();
    for m in pre(r"\b(@I)\s*=\s*&\s*(sp[0-9A-F]+)\s*;").find_all(&before) {
        bases.insert(g(&before, &m, 1).to_vec(), Base::Obj(hex_of(&g(&before, &m, 2)[2..])?));
    }
    for m in pre(r"\b(@I)\s*=\s*(@I)\s*;").find_all(&before) {
        if names.iter().any(|n| n.as_slice() == g(&before, &m, 2)) {
            bases.insert(g(&before, &m, 1).to_vec(), Base::Arg(g(&before, &m, 2).to_vec()));
        }
    }
    let Some(test_base) = bases.get(&test_var).cloned() else { return none };
    let Some(&(test_step, _)) = steps.get(&test_var) else { return none };
    let Base::Obj(test_start) = test_base else { return none };
    if test_step <= 0 {
        return none;
    }
    let test_end = hex_of(&test_obj[2..])?;
    let (count, rest) = ((test_end - test_start).div_euclid(test_step), (test_end - test_start).rem_euclid(test_step));
    if rest != 0 || !(2..=64).contains(&count) {
        return none;
    }
    let mut pointees: BTreeMap<Text, Text> = BTreeMap::new();
    for m in prem(r"^[ \t]*(@I)[ \t]*\*[ \t]*(@I)[ \t]*;").find_all(&before) {
        if size_of_type(&st(g(&before, &m, 1))).is_some() {
            pointees.insert(g(&before, &m, 2).to_vec(), g(&before, &m, 1).to_vec());
        }
    }
    let cursors: BTreeSet<Text> = bases.keys().cloned().collect();
    let step_keys: BTreeSet<Text> = steps.keys().cloned().collect();
    if cursors != step_keys || cursors.len() < 2 {
        return none;
    }

    let access = |var: &Text, number: usize, line: &[char]| -> R<Vec<(usize, usize, Text, i128)>> {
        let (stride, step_line) = steps[var];
        let shift = if number > step_line { stride } else { 0 };
        let v = esc(var);
        let pattern = pre(&format!(
            r"\*\((@I(?:\s+@I)?)\s*\*\)\s*\(\s*\(char\s*\*\)\s*\(\s*(?:\(unsigned short\)\s*)?{v}\s*\)\s*\+\s*(@N)\s*\)|\*\((@I)\s*\*\)\s*{v}\b|(?<![\w)\]*])\*\s*{v}\b(?!\s*(?:\[|\+\+|--))"
        ));
        let mut hits = vec![];
        for m in pattern.find_all(line) {
            let kind: Option<Text> = gt(line, &m, 1)
                .filter(|x| !x.is_empty())
                .or_else(|| gt(line, &m, 3).filter(|x| !x.is_empty()))
                .map(|x| x.to_vec())
                .or_else(|| pointees.get(var).cloned());
            if let Some(kind) = kind {
                if kind.is_empty() {
                    continue;
                }
                let offset = match gt(line, &m, 2).filter(|x| !x.is_empty()) {
                    Some(x) => pyint0(x)? + shift,
                    None => shift,
                };
                hits.push((m[0].unwrap(), m[1].unwrap(), kind, offset));
            }
        }
        Ok(hits)
    };

    let mut new_lines: Vec<Text> = vec![];
    let mut types: BTreeMap<i128, Text> = BTreeMap::new();
    let mut by_len: Vec<&Text> = cursors.iter().collect();
    by_len.sort_by(|a, b| b.len().cmp(&a.len()));
    for (number, line) in lines.iter().enumerate() {
        if steps.keys().any(|v| fm(&format!(r"\s*{}\s*\+=\s*@N\s*;\s*", esc(v)), line).is_some()) {
            continue;
        }
        let mut replaced = line.clone();
        for var in &by_len {
            let hits = access(var, number, &replaced)?;
            for (a, b, kind, offset) in hits.into_iter().rev() {
                let text: Text = match &bases[*var] {
                    Base::Obj(o) => {
                        let stride = steps[*var].0;
                        let k = st(&kind).replace("unsigned ", "u").replace("signed ", "s");
                        let width = size_of_type(k.trim());
                        let Some(width) = width else { return none };
                        if stride.rem_euclid(width) != 0 || offset.rem_euclid(width) != 0 {
                            return none;
                        }
                        types.entry(*o).or_insert_with(|| kind.clone());
                        if types[o] != kind {
                            return none;
                        }
                        let (scale, plus) = (stride.div_euclid(width), offset.div_euclid(width));
                        let mut index = if scale == 1 { "i".to_string() } else { format!("i*{scale}") };
                        if plus > 0 {
                            index.push_str(&format!("+{plus}"));
                        } else if plus < 0 {
                            index.push_str(&format!("{plus}"));
                        }
                        cs(&format!("sp{:X}[{index}]", o))
                    }
                    Base::Arg(arg) => {
                        let stride = steps[*var].0;
                        if kind != cs("u8") {
                            return none;
                        }
                        let mut t = format!("{}[i*{stride}", st(arg));
                        if offset > 0 {
                            t.push_str(&format!("+{offset}"));
                        } else if offset < 0 {
                            t.push_str(&format!("{offset}"));
                        }
                        t.push(']');
                        cs(&t)
                    }
                };
                replaced = join(&[&replaced[..a], &text, &replaced[b..]]);
            }
        }
        if cursors.iter().any(|v| pre(&format!(r"\b{}\b", esc(v))).search(&replaced, 0).is_some()) {
            return none;
        }
        new_lines.push(replaced);
    }
    // stack objects
    let mut declared: BTreeMap<i128, Text> = BTreeMap::new();
    let decls = decl_re();
    for m in decls.find_all(&before) {
        declared.insert(hex_of(g(&before, &m, 3))?, g(&before, &m, 1).to_vec());
    }
    let walked: BTreeSet<i128> = cursors.iter().filter_map(|v| if let Base::Obj(o) = &bases[v] { Some(*o) } else { None }).collect();
    let after_loop = sl(&body, loop_end, body.len()).to_vec();
    let mut scan = before.clone();
    scan.extend_from_slice(&after_loop);
    let mut taken: BTreeSet<i128> = BTreeSet::new();
    for m in re(r"(?&)\s*sp([0-9A-F]+)\b").find_all(&scan) {
        taken.insert(hex_of(g(&scan, &m, 1))?);
    }
    let heads: BTreeSet<i128> = walked.union(&taken).copied().collect();
    if heads.is_empty() || !heads.difference(&walked).all(|h| declared.contains_key(h)) {
        return none;
    }
    let ordered: Vec<i128> = heads.iter().copied().collect();
    let size_decl = |off: i128| -> Option<i128> { declared.get(&off).and_then(|k| size_of_type(&st(k))) };
    let mut run_end = ordered[ordered.len() - 1] + size_decl(ordered[ordered.len() - 1]).unwrap_or(0);
    while declared.contains_key(&run_end) && !heads.contains(&run_end) {
        run_end += match size_decl(run_end) {
            Some(n) if n != 0 => n,
            _ => 1 << 20,
        };
    }
    let mut extents: BTreeMap<i128, i128> = BTreeMap::new();
    for (k, &off) in ordered.iter().enumerate() {
        extents.insert(off, (if k + 1 < ordered.len() { ordered[k + 1] } else { run_end }) - off);
    }
    let mut arrays: BTreeMap<i128, (Text, i128)> = BTreeMap::new();
    for (&off, &extent) in &extents {
        let kind: Text = match types.get(&off).filter(|k| !k.is_empty()).or_else(|| declared.get(&off)) {
            Some(k) => k.clone(),
            None => vec![],
        };
        let width = size_of_type(&st(&kind)).unwrap_or(0);
        if width == 0 || extent.rem_euclid(width) != 0 || extent.div_euclid(width) < 2 {
            return none;
        }
        arrays.insert(off, (kind, extent.div_euclid(width)));
    }
    let mut absorbed: BTreeMap<i128, (i128, i128)> = BTreeMap::new();
    for (&off, kind) in &declared {
        if arrays.contains_key(&off) {
            continue;
        }
        let owner = arrays.keys().copied().filter(|&h| h < off).max();
        let Some(owner) = owner else { return none };
        let osz = size_of_type(&st(&arrays[&owner].0)).unwrap();
        if off >= owner + arrays[&owner].1 * osz || size_of_type(&st(kind)).is_none() {
            return none;
        }
        absorbed.insert(off, (owner, (off - owner).div_euclid(osz)));
    }
    if walked.iter().any(|w| absorbed.contains_key(w)) || !heads.contains(&test_end) {
        return none;
    }
    for v in &cursors {
        if let Base::Obj(o) = &bases[v] {
            if count * steps[v].0 > extents[o] {
                return none;
            }
        }
    }
    let byte_params: BTreeSet<Text> = cursors.iter().filter_map(|v| if let Base::Arg(a) = &bases[v] { Some(a.clone()) } else { None }).collect();

    let tidy = |text: &[char]| -> Text {
        let mut text = text.to_vec();
        for (off, (owner, index)) in absorbed.iter().rev() {
            let r = pre(&format!(r"\bsp{off:X}\b"));
            let rep = cs(&format!("sp{owner:X}[{index}]"));
            text = sub_with(&r, &text, |_, _| rep.clone());
        }
        for off in arrays.keys() {
            let r1 = pre(&format!(r"(?&)\s*sp{off:X}\b"));
            let mark = cs(&format!("@@{off:X}"));
            text = sub_with(&r1, &text, |_, _| mark.clone());
            let r2 = pre(&format!(r"\bsp{off:X}\b(?!\s*\[)"));
            let rep = cs(&format!("sp{off:X}[0]"));
            text = sub_with(&r2, &text, |_, _| rep.clone());
            text = replace_all(&text, &mark, &cs(&format!("sp{off:X}")));
        }
        for var in &byte_params {
            let v = esc(var);
            let r1 = pre(&format!(r"\*\(u8\s*\*\)\s*\(\s*\(char\s*\*\)\s*\(\s*{v}\s*\)\s*\+\s*(\d+)\s*\)"));
            text = sub_with(&r1, &text, |t, m| join(&[var, &cs("["), g(t, m, 1), &cs("]")]));
            let r2 = pre(&format!(r"\*\(u8\s*\*\)\s*{v}\b"));
            let rep = join(&[var, &cs("[0]")]);
            text = sub_with(&r2, &text, |_, _| rep.clone());
        }
        text
    };

    let mut pre_text = before.clone();
    let mut post = after_loop.clone();
    pre_text = sub_with(&decls, &pre_text, |t, m| {
        if declared.contains_key(&hex_of(g(t, m, 3)).unwrap_or(-1)) { vec![] } else { t[m[0].unwrap()..m[1].unwrap()].to_vec() }
    });
    for var in &cursors {
        let v = esc(var);
        pre_text = sub_with(&prem(&format!(r"^[ \t]*[A-Za-z_][\w \t]*\*[ \t]*{v}[ \t]*;[ \t]*\n")), &pre_text, |_, _| vec![]);
        pre_text = sub_with(&prem(&format!(r"^[ \t]*{v}[ \t]*=[^;\n]*;[ \t]*\n")), &pre_text, |_, _| vec![]);
    }
    let mut both = pre_text.clone();
    both.extend_from_slice(&post);
    if pre(r"\bi\b").search(&both, 0).is_some() {
        return none;
    }
    pre_text = tidy(&pre_text);
    post = tidy(&post);
    if let Some(arguments) = call_arguments(asm, &names)? {
        let call = prem(r"^([ \t]*)(@I)\(([^;\n]*)\);");
        if let Some(m) = call.search(&post, 0) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            let given: Vec<Text> = split_on(g(&post, &m, 3), ',').into_iter().filter(|x| !blank_line(x)).collect();
            let replacement: Text = if given.len() >= 4 + arguments.len() || given.len() < 4 {
                post[a..b].to_vec()
            } else {
                let amp = re(r"^&(sp[0-9A-F]+)\Z");
                let mut more: Vec<Text> = vec![];
                for arg in &arguments[given.len() - 4..] {
                    match amp.match_at(arg, 0) {
                        Some(n) => {
                            let full = g(arg, &n, 1).to_vec();
                            let off = hex_of(&full[2..])?;
                            more.push(if arrays.contains_key(&off) { full } else { arg.clone() });
                        }
                        None => more.push(arg.clone()),
                    }
                }
                let joined = more.iter().map(|x| st(x)).collect::<Vec<_>>().join(", ");
                let args3 = g(&post, &m, 3);
                let mut e = args3.len();
                while e > 0 && py_isspace(args3[e - 1]) {
                    e -= 1;
                }
                join(&[g(&post, &m, 1), g(&post, &m, 2), &cs("("), &args3[..e], &cs(", "), &cs(&joined), &cs(");")])
            };
            post = join(&[&post[..a], &replacement, &post[b..]]);
        }
    }
    let mut declarations = String::new();
    for (off, (kind, n)) in arrays.iter().rev() {
        declarations.push_str(&format!("    {} sp{off:X}[{n}];\n", st(kind)));
    }
    declarations.push_str("    s32 i;\n");
    let type_alt = "(?:u8|s8|u16|s16|s32|u32|int)";
    let temps: Vec<Text> = prem(&format!(r"^[ \t]*{type_alt}[ \t]+(temp_\w+)[ \t]*;[ \t]*\n"))
        .find_all(&pre_text)
        .iter()
        .map(|m| g(&pre_text, m, 1).to_vec())
        .collect();
    let kept: Vec<Text> = new_lines.iter().filter(|l| !blank_line(l)).cloned().collect();
    let folded = sorted_runs(&inline_temps(&kept, &temps));
    for t in &temps {
        let te = esc(t);
        let word = pre(&format!(r"\b{te}\b"));
        if !folded.iter().any(|l| word.search(l, 0).is_some()) {
            pre_text = sub_with(&prem(&format!(r"^[ \t]*{type_alt}[ \t]+{te}[ \t]*;[ \t]*\n")), &pre_text, |_, _| vec![]);
        }
    }
    pre_text = sub_with(&re(r"\n{3,}"), &pre_text, |_, _| vec!['\n', '\n']);
    let (mut a, mut b) = (0, pre_text.len());
    while a < b && pre_text[a] == '\n' {
        a += 1;
    }
    while b > a && pre_text[b - 1] == '\n' {
        b -= 1;
    }
    let pre_text = pre_text[a..b].to_vec();
    let sp_store = re(r"\s*sp[0-9A-F]+\[\d+\]\s*=");
    let mut result = vec![];
    for swap in [false, true] {
        let loop_lines: Vec<Text> = folded.iter().map(|l| if swap { swap_or(l) } else { l.clone() }).collect();
        let header: Vec<Text> = split_on(&pre_text, '\n')
            .into_iter()
            .map(|l| if swap && sp_store.match_at(&l, 0).is_some() { swap_or(&l) } else { l })
            .collect();
        let header = header.join(&'\n');
        let mut loop_text = cs(&format!("    for (i = 0; i < {count}; i++) {{\n"));
        loop_text.extend(loop_lines.join(&'\n'));
        loop_text.extend(cs("\n    }\n"));
        let mut tail = post.clone();
        let mut s = 0;
        while s < tail.len() && tail[s] == '\n' {
            s += 1;
        }
        tail.drain(..s);
        while tail.last() == Some(&' ') {
            tail.pop();
        }
        let mut text = join(&[&source[..opening + 1], &cs("\n"), &cs(&declarations), &header, &cs("\n"), &loop_text, &tail, &source[end - 1..]]);
        for var in &byte_params {
            let r = pre(&format!(r"\b(?:void|char|u8|s8)\s*\*\s*{}\b", esc(var)));
            if let Some(m) = r.search(&text, 0) {
                let rep = join(&[&cs("u8 *"), var]);
                text = join(&[&text[..m[0].unwrap()], &rep, &text[m[1].unwrap()..]]);
            }
        }
        result.push((FAMILY.to_string(), text));
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let known = [
        "stack_unpack_loop_repairs.variants",
        "stack_unpack_loop_repairs.normalized",
        "stack_unpack_loop_repairs.without_homes",
        "stack_unpack_loop_repairs.call_arguments",
    ];
    if !known.contains(&name) {
        return Some("ni".into());
    }
    let first = text(a[0]);
    let digit_unicode = |t: &[char]| t.iter().any(|c| !c.is_ascii() && c.is_numeric());
    if digit_unicode(&first) || (name.ends_with("variants") && a.len() > 2 && digit_unicode(&text(a[2]))) {
        return Some("ni".into());
    }
    Some(match name {
        "stack_unpack_loop_repairs.normalized" => s(&normalized(&first)),
        "stack_unpack_loop_repairs.without_homes" => s(&without_homes(&first)),
        "stack_unpack_loop_repairs.call_arguments" => {
            let params: Vec<Text> = items(a[1]).iter().map(|x| text(x)).collect();
            match call_arguments(&first, &params) {
                Ok(Some(v)) => list(&v, |x| s(x)),
                Ok(None) => "none".to_string(),
                Err(Raises) => "ni".to_string(),
            }
        }
        _ => {
            let asm = a.get(2).map_or(vec![], |x| text(x));
            match variants(&first, &text(a[1]), &asm) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(Raises) => "ni".to_string(),
            }
        }
    })
}
