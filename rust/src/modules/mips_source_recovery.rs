//! mips_source_recovery.py: MIPS operand evidence for bounded private source hypotheses, never a match verdict.
//! Every function answers what the Python answers; `Err(())` is where the Python raises (`int('-007', 0)`, and the
//! `incoming_arguments` cases of mips_runtime), so the caller keeps the Python.
use super::csource::splitlines;
use super::mips::{py_int, PyInt};
use super::mips_runtime::incoming_arguments;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const NUMBER: &str = r"-?(?:0x[0-9a-fA-F]+|\d+)";
const MEM_OPS: &str = r"(?:lb|lbu|lh|lhu|lw|lwc1|ldc1|sb|sh|sw|swc1|sdc1)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn search(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(p).search(t, 0)
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |i| i + 1);
    &t[a..b]
}
/// `int(text, 0)`: Err where Python raises (or where the port cannot say).
fn int0(t: &[char]) -> R<i128> {
    match py_int(t, 0) {
        PyInt::Value(v) => Ok(v),
        _ => Err(()),
    }
}
fn contains(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}
fn starts_s(t: &[char]) -> bool {
    t.first() == Some(&'s')
}
/// `line.split('*/', 1)[-1].strip()`.
fn after_comment(line: &[char]) -> Text {
    match line.windows(2).position(|w| w == ['*', '/']) {
        Some(i) => strip(&line[i + 2..]).to_vec(),
        None => strip(line).to_vec(),
    }
}
/// The asm with each line's comment cut: `'\n'.join(...)`.
fn plain_text(asm: &[char]) -> Text {
    let mut out = vec![];
    for (i, l) in splitlines(asm).into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend(after_comment(l));
    }
    out
}

/// One row of the comparison: `(mark, target, own)`.
pub type Row = (Text, Text, Text);

/// A dict's wire spelling: `[[key,value],...]`.
fn dict(pairs: &[(&str, String)]) -> String {
    format!("[{}]", pairs.iter().map(|(k, v)| format!("[{},{}]", super::fmt::s(&cs(k)), v)).collect::<Vec<_>>().join(","))
}
fn ss(t: &[char]) -> String {
    super::fmt::s(t)
}

/// `operand_changes(rows)`: each differing memory offset (`field`) or immediate (`constant`) as a wire dict.
pub fn operand_changes(rows: &[Row]) -> R<Vec<String>> {
    let mut result = vec![];
    let field = format!(r"({MEM_OPS}\s+[^,]+,\s*)({NUMBER})(\(\$[^)]+\))");
    let constant = format!(r"((?:sltiu?|addiu|ori|andi|xori)\s+[^,]+,\s*[^,]+,\s*)({NUMBER})");
    for (i, (mark, target, own)) in rows.iter().enumerate() {
        if mark == &[' '] {
            continue;
        }
        let (a, b) = (fm(&field, target), fm(&field, own));
        if let (Some(a), Some(b)) = (&a, &b) {
            if gt(target, a, 1) == gt(own, b, 1) && gt(target, a, 3) == gt(own, b, 3) && !contains(gt(target, a, 3), "$sp") {
                let (old, new) = (int0(gt(own, b, 2))?, int0(gt(target, a, 2))?);
                result.push(dict(&[
                    ("row", i.to_string()),
                    ("kind", ss(&cs("field"))),
                    ("old", old.to_string()),
                    ("new", new.to_string()),
                    ("store", super::fmt::b(starts_s(target))),
                ]));
                continue;
            }
        }
        let (a, b) = (fm(&constant, target), fm(&constant, own));
        if let (Some(a), Some(b)) = (&a, &b) {
            if gt(target, a, 1) == gt(own, b, 1) && !contains(gt(target, a, 1), "$sp") {
                let (old, new) = (int0(gt(own, b, 2))?, int0(gt(target, a, 2))?);
                result.push(dict(&[("row", i.to_string()), ("kind", ss(&cs("constant"))), ("old", old.to_string()), ("new", new.to_string())]));
            }
        }
    }
    Ok(result)
}

/// `blocks(asm, starts, end)`: `[[address, dict], ...]` in address order, as a wire list.
pub fn blocks(asm: &[char], starts: &[i128], end: i128) -> String {
    let line_re = re(r"/\*\s*[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s+[0-9A-Fa-f]{8}\s*\*/\s*(.+)");
    let mut instructions: Vec<(i128, Text)> = vec![];
    for line in splitlines(asm) {
        if let Some(m) = line_re.search(line, 0) {
            let addr = i128::from_str_radix(&gt(line, &m, 1).iter().collect::<String>(), 16).unwrap();
            instructions.push((addr, strip(gt(line, &m, 2)).to_vec()));
        }
    }
    let mut set: BTreeSet<i128> = starts.iter().copied().collect();
    set.insert(end);
    let boundaries: Vec<i128> = set.into_iter().collect();
    let (sym_re, reg_re, tmp_re, data_re, exit_re, call_re) = (
        re(r"\bD_[0-9A-Fa-f]{8}\b"),
        re(r"\$\w+"),
        re(r"\$(?:t[0-9]|s[0-7]|at)\Z"),
        re(r"\bD_[0-9A-Fa-f]{8}\b"),
        re(r"\.L[0-9A-Fa-f]+"),
        re(r"\bjal\s+(\w+)"),
    );
    let mut out = vec![];
    for w in boundaries.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ins: Vec<&Text> = instructions.iter().filter(|(ad, _)| a <= *ad && *ad < b).map(|(_, t)| t).collect();
        if ins.is_empty() {
            continue;
        }
        let mut joined: Text = vec![];
        for (i, t) in ins.iter().enumerate() {
            if i > 0 {
                joined.push('\n');
            }
            joined.extend(*t);
        }
        let mut symbols: Vec<Text> = vec![];
        for m in sym_re.find_all(&joined) {
            let s = joined[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !symbols.contains(&s) {
                symbols.push(s);
            }
        }
        let terminates = ins.iter().any(|t| search(r"b\s+|jr\s+\$ra", t).map_or(false, |m| m[0] == Some(0)));
        if !terminates {
            continue;
        }
        let mut registers: Vec<Text> = vec![];
        let mut sig: Text = vec![];
        let mut at = 0;
        for m in reg_re.find_all(&joined) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            sig.extend(&joined[at..s]);
            let n = &joined[s..e];
            if tmp_re.match_at(n, 0).is_none() {
                sig.extend(n);
            } else {
                let k = match registers.iter().position(|r| r == n) {
                    Some(k) => k,
                    None => {
                        registers.push(n.to_vec());
                        registers.len() - 1
                    }
                };
                sig.extend(cs(&format!("$tmp{k}")));
            }
            at = e;
        }
        sig.extend(&joined[at..]);
        let sub = |t: &[char], r: &Regex, with: &str| -> Text {
            let mut o = vec![];
            let mut at = 0;
            for m in r.find_all(t) {
                o.extend(&t[at..m[0].unwrap()]);
                o.extend(cs(with));
                at = m[1].unwrap();
            }
            o.extend(&t[at..]);
            o
        };
        let sig = sub(&sig, &data_re, "DATA");
        let sig = sub(&sig, &exit_re, "EXIT");
        let calls: Vec<Text> = call_re.find_all(&joined).iter().map(|m| gt(&joined, m, 1).to_vec()).collect();
        let d = dict(&[
            ("symbols", super::fmt::list(&symbols, |s| ss(s))),
            ("signature", ss(&sig)),
            ("calls", super::fmt::list(&calls, |s| ss(s))),
        ]);
        out.push(format!("[{a},{d}]"));
    }
    format!("[{}]", out.join(","))
}

/// `recovery_hints(asm, rows)`: the review messages.
pub fn recovery_hints(asm: &[char], rows: &[Row]) -> Vec<Text> {
    let mut result: Vec<Text> = vec![];
    let text = plain_text(asm);
    if search(r"\bjal\b", &text).is_some() && search(r"\$(?:a[0-3]|t[0-9])", &text).is_some() {
        for m in re(r"\bjal\s+\w+\n[^\n]*\n").find_all(&text) {
            let tail = &text[m[1].unwrap()..];
            if search(r"\([^)]*\$a3\)", tail).is_some() && search(r"\b(?:lw|or|move|addiu)\s+\$a3\b", tail).is_none() {
                result.push(cs("Possible internal-call ABI: target keeps an argument pointer in $a3 across a call. Try the original translation unit and internal helper definitions; isolated-source permutations may not reproduce compiler clobber knowledge."));
                break;
            }
        }
    }
    if contains(&text, "$fa0") || contains(&text, "$f12") {
        if search(&format!(r"\blw\s+\$\w+,\s*{NUMBER}\(\$a0\)"), &text).is_some() && search(r"\b(?:mtc1|jal)\b", &text).is_none() {
            result.push(cs("Possible private pointer/float entry ABI: target consumes $a0 and incoming $f12 without a transfer. Check original static helper and translation-unit context before changing the signature."));
        }
    }
    let marks: Vec<&Text> = rows.iter().map(|r| &r.0).filter(|m| **m != [' ']).collect();
    if !marks.is_empty() && marks.iter().all(|m| **m == ['r'] || **m == ['s']) {
        result.push(cs("Register/frame-only mismatch: prioritize bounded scheduling/context trials; unrelated retail control-flow edits are unsupported."));
    }
    result
}

/// `tail_branch(asm)`: the one terminal conditional-clear/flag-set shape as a wire dict, or None.
pub fn tail_branch(asm: &[char]) -> R<Option<String>> {
    let all: Vec<&[char]> = splitlines(asm);
    let lines: Vec<Text> = all.iter().filter(|l| contains(l, "*/")).map(|l| after_comment(l)).collect();
    let mem = format!(r"lw\s+(\$\w+),\s*({NUMBER})\((\$\w+)\)");
    let n = lines.len() as isize - 7;
    for i in 0..n.max(0) as usize {
        let Some(a) = fm(&mem, &lines[i]) else { continue };
        let (a1, a2, a3) = (gt(&lines[i], &a, 1), gt(&lines[i], &a, 2), gt(&lines[i], &a, 3));
        let Some(branch) = fm(&format!(r"beql\s+{},\s*\$zero,\s*(\.L[0-9A-Fa-f]+)", esc(a1)), &lines[i + 1]) else { continue };
        if fm(&format!(r"lw\s+\$ra,\s*{NUMBER}\(\$sp\)"), &lines[i + 2]).is_none() {
            continue;
        }
        let clear = fm(&format!(r"sw\s+\$zero,\s*({NUMBER})\({}\)", esc(a3)), &lines[i + 3]);
        let load = fm(&mem, &lines[i + 4]);
        let flag = fm(&format!(r"ori\s+(\$\w+),\s*(\$\w+),\s*({NUMBER})"), &lines[i + 5]);
        let (Some(clear), Some(load), Some(flag)) = (clear, load, flag) else { continue };
        let (l1, l2, l3) = (gt(&lines[i + 4], &load, 1), gt(&lines[i + 4], &load, 2), gt(&lines[i + 4], &load, 3));
        let (f1, f2, f3) = (gt(&lines[i + 5], &flag, 1), gt(&lines[i + 5], &flag, 2), gt(&lines[i + 5], &flag, 3));
        if f2 != l1 {
            continue;
        }
        if fm(&format!(r"sw\s+{},\s*{}\({}\)", esc(f1), esc(l2), esc(l3)), &lines[i + 6]).is_none() {
            continue;
        }
        let mut needle = gt(&lines[i + 1], &branch, 1).to_vec();
        needle.push(':');
        let Some(label) = asm.windows(needle.len()).position(|w| w == &needle[..]) else { continue };
        let tail: Vec<Text> = splitlines(&asm[label..]).into_iter().filter(|s| contains(s, "*/")).map(|s| after_comment(s)).collect();
        if tail.len() != 3
            || fm(&format!(r"addiu\s+\$sp,\s*\$sp,\s*{NUMBER}"), &tail[0]).is_none()
            || fm(r"jr\s+\$ra", &tail[1]).is_none()
            || tail[2] != cs("nop")
        {
            continue;
        }
        let mut origins: HashMap<Text, Option<i128>> = (0..4).map(|n| (cs(&format!("$a{n}")), Some(n as i128))).collect();
        let mut slots: HashMap<i128, Option<i128>> = HashMap::new();
        let mut pending = false;
        let (mv, sv, rs) = (
            format!(r"or\s+(\$\w+),\s*(\$\w+),\s*\$zero"),
            format!(r"sw\s+(\$\w+),\s*({NUMBER})\(\$sp\)"),
            format!(r"lw\s+(\$\w+),\s*({NUMBER})\(\$sp\)"),
        );
        for line in &lines[..i] {
            let prior = pending;
            pending = false;
            if let Some(m) = fm(&mv, line) {
                let v = origins.get(gt(line, &m, 2)).copied().flatten();
                origins.insert(gt(line, &m, 1).to_vec(), v);
            } else if let Some(m) = fm(&sv, line) {
                let v = origins.get(gt(line, &m, 1)).copied().flatten();
                slots.insert(int0(gt(line, &m, 2))?, v);
            } else if let Some(m) = fm(&rs, line) {
                let v = slots.get(&int0(gt(line, &m, 2))?).copied().flatten();
                origins.insert(gt(line, &m, 1).to_vec(), v);
            } else if re(r"jal\s+").match_at(line, 0).is_some() {
                pending = true;
            } else if re(r"(?:l\w+|addiu|addu|ori|andi|xori|sll)\s+").match_at(line, 0).is_some() {
                if let Some(d) = search(r"\$\w+", line) {
                    origins.remove(&line[d[0].unwrap()..d[1].unwrap()]);
                }
            }
            if prior {
                let keep = re(r"\$(?:a[0-3]|t[0-9]|v[01]|at)\Z");
                origins.retain(|k, _| keep.match_at(k, 0).is_none());
            }
        }
        let p = origins.get(a3).copied().flatten();
        let q = origins.get(l3).copied().flatten();
        let values = [int0(a2)?, int0(gt(&lines[i + 3], &clear, 1))?, int0(l2)?, int0(f3)?];
        let (Some(p), Some(q)) = (p, q) else { continue };
        if p == q || values.iter().any(|&v| v < 0 || v > 65535) || values[3] == 0 {
            continue;
        }
        return Ok(Some(dict(&[
            ("condition_arg", p.to_string()),
            ("object_arg", q.to_string()),
            ("test", values[0].to_string()),
            ("clear", values[1].to_string()),
            ("flags", values[2].to_string()),
            ("mask", values[3].to_string()),
            ("instructions", super::fmt::list(&lines[i..i + 7], |s| ss(s))),
        ])));
    }
    Ok(None)
}

/// `extra_narrowing(rows)`: candidate-only integer normalizations as wire dicts (at most four).
pub fn extra_narrowing(rows: &[Row]) -> R<Vec<String>> {
    let mut result = vec![];
    let extra: Vec<(usize, &Text)> = rows.iter().enumerate().filter(|(_, r)| r.0 == ['>'] && !r.2.is_empty()).map(|(i, r)| (i, &r.2)).collect();
    for (i, own) in &extra {
        if let Some(m) = fm(&format!(r"andi\s+\$\w+,\s*\$\w+,\s*({NUMBER})"), own) {
            let v = int0(gt(own, &m, 1))?;
            if v == 255 || v == 65535 {
                result.push(dict(&[("row", i.to_string()), ("width", if v == 255 { "8" } else { "16" }.into()), ("unsigned", super::fmt::b(true))]));
            }
        }
    }
    for w in extra.windows(2) {
        let ((i, a), (j, b)) = (w[0], w[1]);
        let left = fm(&format!(r"sll\s+(\$\w+),\s*\$\w+,\s*({NUMBER})"), a);
        let right = fm(&format!(r"(sra|srl)\s+\$\w+,\s*(\$\w+),\s*({NUMBER})"), b);
        if let (Some(left), Some(right)) = (left, right) {
            if j == i + 1 && gt(a, &left, 1) == gt(b, &right, 2) && gt(a, &left, 2) == gt(b, &right, 3) {
                let amount = int0(gt(a, &left, 2))?;
                if amount == 16 || amount == 24 {
                    result.push(dict(&[
                        ("row", i.to_string()),
                        ("width", (32 - amount).to_string()),
                        ("unsigned", super::fmt::b(gt(b, &right, 1) == ['s', 'r', 'l'])),
                    ]));
                }
            }
        }
    }
    result.truncate(4);
    Ok(result)
}

/// `private_abi(asm, rows)`: a context lead as a wire dict, or None.
pub fn private_abi(asm: &[char], rows: &[Row]) -> R<Option<String>> {
    let text = plain_text(asm);
    let transfer = rows.iter().any(|(m, _, own)| m == &['>'] && fm(r"mtc1\s+\$a[0-3],\s*\$(?:f12|fa0)", own).is_some());
    let incoming = incoming_arguments(asm)?;
    let return_float = search(r"\bjr\s+\$ra\n\s*mov\.s\s+\$\w+,\s*\$(?:f12|fa0)\b", &text).is_some();
    let mixed = incoming.mixed || (incoming.integer.iter().any(|x| x == "$a0") && return_float);
    let displaced = rows.iter().filter(|(_, t, o)| !o.is_empty() && !t.is_empty()).any(|(m, t, o)| {
        let first = |x: &[char]| -> Text { x.split(|&c| py_isspace(c)).find(|w| !w.is_empty()).unwrap_or(&[]).to_vec() };
        m != &[' '] && contains(t, "$a0") && contains(o, "$a1") && re(r"(?:sra|andi|addiu)\s+").match_at(t, 0).is_some() && first(t) == first(o)
    });
    let lead = |kind: &str, message: &str| Some(dict(&[("kind", ss(&cs(kind))), ("message", ss(&cs(message)))]));
    if (transfer || displaced) && mixed && search(r"\b(?:mtc1|jal|jalr)\b", &text).is_none() {
        return Ok(lead("mixed-pointer-float-entry", "Measured mixed integer/float entry: prioritize original inline/translation-unit context. Ordinary signature-width/storage trials are deferred; no register binding was invented."));
    }
    if let Some(c) = search(r"\bor\s+\$a3,\s*\$a0,\s*\$zero", &text) {
        if !rows.is_empty() {
            let tail = &text[c[1].unwrap()..];
            if re(r"\bjal\b").find_all(tail).len() >= 2 && search(r"\([^)]*\$a3\)", tail).is_some() && search(r"\b(?:lw|ld|or|move|addiu|addu)\s+\$a3\b", tail).is_none() {
                return Ok(lead("retained-caller-saved-argument", "Target retains an argument in $a3 across multiple calls. Prioritize actual callee definitions and translation-unit clobber context before ordinary signature changes."));
            }
        }
    }
    if !rows.is_empty() {
        let mut defined: Vec<Text> = vec![];
        for line in splitlines(&text) {
            if re(r"(?:b\w*|j\w*)\s").match_at(line, 0).is_some() {
                break;
            }
            if let Some(load) = fm(&format!(r"(l[bhw]u?)\s+\$\w+,\s*({NUMBER})\((\$t[0-9])\)"), line) {
                if !defined.iter().any(|d| d == gt(line, &load, 3)) {
                    let pat = format!(r"{}\s+\$\w+,\s*{}\(\$a[0-3]\)", esc(gt(line, &load, 1)), esc(gt(line, &load, 2)));
                    let measured = rows.iter().any(|(m, t, o)| m != &[' '] && strip(t) == line && fm(&pat, o).is_some());
                    if measured {
                        return Ok(lead("temporary-register-entry", "Target reads an incoming pointer through an undefined temporary register while the candidate uses an ordinary argument at the same offset. Prioritize original whole-unit call/entry context; do not invent a register binding."));
                    }
                }
            }
            if re(r"(?:s[bhdw]|swc1|sdc1)\s").match_at(line, 0).is_none() {
                if let Some(d) = re(r"\w+\s+(\$\w+),").match_at(line, 0) {
                    let r = gt(line, &d, 1).to_vec();
                    if !defined.contains(&r) {
                        defined.push(r);
                    }
                }
            }
        }
    }
    if !rows.is_empty() {
        for cap in re(r"\b(?:move|or)\s+(\$t[0-9]),\s*\$a[0-3](?:,\s*\$zero)?\n").find_all(&text) {
            let register = gt(&text, &cap, 1);
            let tail = &text[cap[1].unwrap()..];
            let Some(call) = search(r"\bjal\s+\w+\n", tail) else { continue };
            let Some(usage) = search(&format!(r"\({}\)", esc(register)), &tail[call[1].unwrap()..]) else { continue };
            let live = &tail[..call[1].unwrap() + usage[1].unwrap()];
            if search(&format!(r"\b(?:sw|sd)\s+{},[^\n]*\(\$sp\)", esc(register)), live).is_some() {
                continue;
            }
            if search(&format!(r"\b\w+\s+{},", esc(register)), live).is_some() {
                continue;
            }
            return Ok(lead("retained-caller-saved-temporary", "Target keeps an incoming pointer in a caller-saved temporary across a call without a spill/reload. Try actual same-unit callee/clobber context; this does not invent a register binding."));
        }
    }
    Ok(None)
}

/// `pointer_snapshot_order(asm)`: a `lw ...%lo(...)` followed by two byte stores in the same straight-line region.
pub fn pointer_snapshot_order(asm: &[char]) -> bool {
    let stop = re(r"\b(?:b\w*|j\w*)\s");
    let sb = re(r"\bsb\b");
    for hit in re(r"\blw\s+[^\n]*%lo\([^)]+\)").find_all(asm) {
        let mut tail: Vec<&[char]> = vec![];
        for line in splitlines(&asm[hit[1].unwrap()..]).into_iter().skip(1).take(17) {
            if stop.search(line, 0).is_some() {
                break;
            }
            tail.push(line);
        }
        if tail.iter().filter(|l| sb.search(l, 0).is_some()).count() >= 2 {
            return true;
        }
    }
    false
}

fn rows_of(a: &str) -> Vec<Row> {
    use super::fmt::{items, text};
    items(a)
        .into_iter()
        .map(|r| {
            let f = items(r);
            (text(f[0]), text(f[1]), text(f[2]))
        })
        .collect()
}

fn list_out(r: R<Vec<String>>) -> String {
    match r {
        Ok(v) => format!("[{}]", v.join(",")),
        Err(()) => "ni".into(),
    }
}
fn opt_out(r: R<Option<String>>) -> String {
    match r {
        Ok(Some(v)) => v,
        Ok(None) => "none".into(),
        Err(()) => "ni".into(),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{b, items, list, text};
    Some(match name {
        "mips_source_recovery.operand_changes" => list_out(operand_changes(&rows_of(a[0]))),
        "mips_source_recovery.blocks" => {
            let starts: Vec<i128> = items(a[1]).iter().map(|x| x.parse().unwrap()).collect();
            blocks(&text(a[0]), &starts, a[2].parse().unwrap())
        }
        "mips_source_recovery.recovery_hints" => list(&recovery_hints(&text(a[0]), &rows_of(a[1])), |s| ss(s)),
        "mips_source_recovery.tail_branch" => opt_out(tail_branch(&text(a[0]))),
        "mips_source_recovery.extra_narrowing" => list_out(extra_narrowing(&rows_of(a[0]))),
        "mips_source_recovery.private_abi" => opt_out(private_abi(&text(a[0]), &rows_of(a[1]))),
        "mips_source_recovery.pointer_snapshot_order" => b(pointer_snapshot_order(&text(a[0]))),
        _ => return None,
    })
}
