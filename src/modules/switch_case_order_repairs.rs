//! switch_case_order_repairs.py: a switch's arms in the order the game's source had them, and the empty case its compare
//! tree tests. Public Python-named functions: `variants(source, name, asm='')`. `None` ("ni") where Python raises or
//! an integer literal passes 127 bits (`int(text, 0)` on a spelling Python rejects, a missing closing brace).
//!
//! Each arm of a longer switch is moved to its end too. GCC's cross-jumping (jump.c) compares the code
//! before each `break`'s jump with the code before the switch's end first, then with the other arms', so which arm stands
//! last says which arms share a tail and where the shared copy stays (a 600-instruction GBA text editor whose target kept
//! one of five equal tails apart, GCC 3.0 -O2: 3760 -> 0 with every arm's own C unchanged).
//!
//! A Thumb switch through a jump table (`ldr r3, [r3, r2]; mov pc, r3`) has its table right after the jump, whether the
//! listing decoded it or shows its bytes, so the arms are offered in the order of the addresses in it, whatever their
//! number: that is the order the source had them in, but for arms whose code was cross-jumped into another's. m2c and a
//! plain reading write them by value (a 160-instruction GBA text editor's five arms, GCC 3.0 -O2: 3430 -> 250).
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::Arena;
use super::mips_returns::instructions;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use super::wave24a_util::{esc, fullmatch};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "switch_case_order";
const LOCAL_LABEL_FAMILY: &str = "switch_case_local_label_order";
const LOWER_EMPTY_FAMILY: &str = "switch_empty_lower_case";
const LIMIT: usize = 8;
/// A switch with more arms than this gets no arm-last children (one per arm).
const LAST_ARMS: usize = 16;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const LABEL: &str = r"^[ \t]*(?:case\s+([^:]+?)\s*|default\s*):";
const NAMED_LABEL: &str = r"(?:^|(?<=[;{}:]))\s*([A-Za-z_]\w*)\s*:(?!:)";

fn cs(s: &str) -> Text {
    s.chars().collect()
}

/// `int(text, 0)`: `Ok(None)` when Python raises `ValueError`, `Err` for a value past 127 bits or non-ASCII digits.
pub fn int0(text: &[char]) -> Result<Option<i128>, ()> {
    let t = strip(text);
    if !t.iter().all(|c| c.is_ascii()) {
        return Err(());
    }
    let (neg, rest) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let (base, digits): (u32, &[char]) = if rest.len() >= 2 && rest[0] == '0' && matches!(rest[1], 'x' | 'X') {
        (16, &rest[2..])
    } else if rest.len() >= 2 && rest[0] == '0' && matches!(rest[1], 'o' | 'O') {
        (8, &rest[2..])
    } else if rest.len() >= 2 && rest[0] == '0' && matches!(rest[1], 'b' | 'B') {
        (2, &rest[2..])
    } else {
        (10, rest)
    };
    let digits = if base != 10 && digits.first() == Some(&'_') { &digits[1..] } else { digits };
    if digits.is_empty() {
        return Ok(None);
    }
    let mut value: i128 = 0;
    let mut prev_digit = false;
    let mut plain: Text = vec![];
    for (k, &c) in digits.iter().enumerate() {
        if c == '_' {
            if !prev_digit || k + 1 == digits.len() {
                return Ok(None);
            }
            prev_digit = false;
            continue;
        }
        let Some(d) = c.to_digit(base) else { return Ok(None) };
        prev_digit = true;
        plain.push(c);
        value = value.checked_mul(base as i128).and_then(|v| v.checked_add(d as i128)).ok_or(())?;
    }
    if base == 10 && plain.len() > 1 && plain[0] == '0' && plain.iter().any(|&c| c != '0') {
        return Ok(None);
    }
    Ok(Some(if neg { -value } else { value }))
}

/// `_number(text)`.
fn number(text: &[char]) -> R<Option<i128>> {
    let mut t = strip(text);
    while let Some(c) = t.last() {
        if matches!(c, 'u' | 'U' | 'l' | 'L') { t = &t[..t.len() - 1]; } else { break; }
    }
    int0(t)
}

type Jumps = BTreeMap<Text, Vec<usize>>;

fn labels_are_internal(body: &[char], arm_start: usize, arm_end: usize, jumps: &Jumps) -> R<bool> {
    let named = re_m(NAMED_LABEL);
    let labels: BTreeSet<Text> = finditer(&named, body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).filter(|l| *l != cs("default")).collect();
    if labels.is_empty() {
        return Ok(true);
    }
    let mut a = Arena::empty();
    let Ok(root) = a.parse(body, 0, body.len()) else { return Ok(false) };
    let last = *a.lists[root].last().ok_or(())?;
    let t = &body[a.sts[last].start..a.sts[last].end];
    // re.S: `.` is not used, so the flag changes nothing here
    if fullmatch(r"(?:break|return\b[^;]*)\s*;", t).is_none() {
        return Ok(false);
    }
    Ok(labels.iter().all(|l| jumps.get(l).map_or(false, |v| !v.is_empty() && v.iter().all(|&p| arm_start <= p && p < arm_end))))
}

fn depth(t: &[char], start: usize, at: usize) -> i64 {
    t[start..at].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum()
}

type Group = (usize, usize, Vec<Option<i128>>);

fn arms(clean: &[char], start: usize, end: usize, jumps: &Jumps) -> R<Option<Vec<Group>>> {
    let label = re_m(LABEL);
    let labels: Vec<Vec<Option<usize>>> = finditer(&label, clean, start, end).into_iter().filter(|m| depth(clean, start, m[0].unwrap()) == 0).collect();
    if labels.len() < 2 {
        return Ok(None);
    }
    let mut groups = vec![];
    let mut i = 0;
    let tail = re(r"(?:\bbreak|\breturn\b[^;]*)\s*;$");
    while i < labels.len() {
        let first = &labels[i];
        let mut j = i;
        while j + 1 < labels.len() && strip(slice(clean, labels[j][1].unwrap(), labels[j + 1][0].unwrap())).is_empty() {
            j += 1;
        }
        let arm_end = if j + 1 < labels.len() { labels[j + 1][0].unwrap() } else { end };
        let body = strip(slice(clean, labels[j][1].unwrap(), arm_end));
        if tail.search(body, 0).is_none() || !labels_are_internal(body, labels[j][1].unwrap(), arm_end, jumps)? {
            return Ok(None);
        }
        let mut values = vec![];
        for m in &labels[i..=j] {
            values.push(if m[2].is_some() { number(group(clean, m, 1))? } else { None });
        }
        groups.push((first[0].unwrap(), arm_end, values));
        i = j + 1;
    }
    Ok(Some(groups))
}

fn lower_empty_targets(asm: &[char]) -> R<BTreeSet<(i128, i128, i128)>> {
    let rows = if asm.is_empty() { vec![] } else { instructions(asm) };
    let mut offsets = BTreeSet::new();
    let byte_re = format!(r"lb\s+(\$\w+),\s*({NUMBER})\(\$\w+\)");
    let li_re = format!(r"addiu\s+(\$\w+),\s*\$zero,\s*({NUMBER})");
    let slti_re = format!(r"slti\s+(\$\w+),\s*(\$\w+),\s*({NUMBER})");
    if rows.len() < 7 {
        return Ok(offsets);
    }
    for i in 0..rows.len() - 6 {
        let w = &rows[i..i + 7];
        let (byte, low, first, compare, check, high, second) = (&w[0], &w[1], &w[2], &w[3], &w[4], &w[5], &w[6]);
        let (Some(access), Some(left), Some(right), Some(bound)) = (fullmatch(&byte_re, byte), fullmatch(&li_re, low), fullmatch(&li_re, high), fullmatch(&slti_re, compare)) else { continue };
        if group(byte, &access, 1) != group(compare, &bound, 2) || group(high, &right, 2) != group(compare, &bound, 3) {
            continue;
        }
        let first_branch = format!(r"beq\s+{},\s*{},", esc(group(byte, &access, 1)), esc(group(low, &left, 1)));
        let middle_branch = format!(r"bnez\s+{},", esc(group(compare, &bound, 1)));
        let last_branch = format!(r"beq\s+{},\s*{},", esc(group(byte, &access, 1)), esc(group(high, &right, 1)));
        if re(&first_branch).match_at(first, 0).is_some() && re(&middle_branch).match_at(check, 0).is_some() && re(&last_branch).match_at(second, 0).is_some() {
            let get = |t: &[char], m: &[Option<usize>], k: usize| -> R<i128> { int0(group(t, m, k))?.ok_or(()) };
            offsets.insert((get(byte, &access, 2)?, get(low, &left, 2)?, get(high, &right, 2)?));
        }
    }
    Ok(offsets)
}

fn lower_empty_case(clean: &[char], opening: usize, selector_start: usize, selector_end: usize, values: &[Vec<Option<i128>>], targets: &BTreeSet<(i128, i128, i128)>) -> R<Option<i128>> {
    if targets.is_empty() || values.len() != 2 || values[0].len() != 1 || values[1].len() != 1 {
        return Ok(None);
    }
    let (Some(low), Some(high)) = (values[0][0], values[1][0]) else { return Ok(None) };
    if low < 1 || high != low + 1 {
        return Ok(None);
    }
    let selector = strip(slice(clean, selector_start, selector_end));
    if fullmatch(r"[A-Za-z_]\w*", selector).is_none() {
        return Ok(None);
    }
    let head = super::pattern_repairs::rstrip(slice(clean, opening, selector_start));
    let sel: String = selector.iter().collect();
    let Some(pre) = re(&format!(r"\b{sel}\s*=\s*([^;{{}}]+);\s*switch\s*\($")).search(head, 0) else { return Ok(None) };
    let p1 = group(head, &pre, 1);
    let Some(off) = re(&format!(r"[, +]\s*({NUMBER})\s*\)+\s*$")).search(p1, 0) else { return Ok(None) };
    let v = int0(group(p1, &off, 1))?.ok_or(())?;
    Ok(if targets.contains(&(v, low, high)) { Some(low - 1) } else { None })
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    fn go(cur: &mut Vec<usize>, used: &mut Vec<bool>, n: usize, out: &mut Vec<Vec<usize>>) {
        if cur.len() == n {
            out.push(cur.clone());
            return;
        }
        for k in 0..n {
            if !used[k] {
                used[k] = true;
                cur.push(k);
                go(cur, used, n, out);
                cur.pop();
                used[k] = false;
            }
        }
    }
    let mut out = vec![];
    go(&mut vec![], &mut vec![false; n], n, &mut out);
    out
}

fn rstrip_nl_space(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && (t[e - 1] == '\n' || t[e - 1] == ' ') {
        e -= 1;
    }
    &t[..e]
}

/// The constants of each run of `li $sN, K` in the target: loop.c hoists the arms' constants in their source order.
fn hoisted_runs(asm: &[char]) -> Vec<Vec<i128>> {
    let load = re(r"^(?:li\s+\$s[0-8]\s*,|addiu\s+\$s[0-8]\s*,\s*\$zero\s*,)\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))$");
    let mut runs: Vec<Vec<i128>> = vec![vec![]];
    for line in asm.split(|&c| c == '\n') {
        let start = line.windows(2).rposition(|w| w == ['*', '/']).map_or(0, |i| i + 2);
        let line = strip(&line[start..]);
        let value = load.search(line, 0).and_then(|m| {
            let text: String = group(line, &m, 1).iter().collect();
            let (sign, text) = text.strip_prefix('-').map_or((1, text.as_str()), |r| (-1, r));
            let v = text.strip_prefix("0x").map_or_else(|| text.parse::<i128>().ok(), |h| i128::from_str_radix(h, 16).ok());
            v.map(|v| sign * v)
        });
        match value {
            Some(v) => runs.last_mut().unwrap().push(v),
            None if !runs.last().unwrap().is_empty() => runs.push(vec![]),
            None => {}
        }
    }
    runs.retain(|r| r.len() >= 2);
    runs
}

/// Arm orders read from the target, for arms that are each `LV = K; break;` on one lvalue with distinct constants:
/// the hoisted ones in the run's order, the others (zero needs no hoist) first, then last.
fn hoisted_orders(texts: &[Text], runs: &[Vec<i128>]) -> Vec<Vec<usize>> {
    let arm = re(r"^\s*(?:case[^:]*:\s*)+([^=;{}]+?)\s*=\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*;\s*break\s*;\s*$");
    let mut stored: Vec<(Text, i128)> = vec![];
    for t in texts {
        let Some(m) = arm.search(t, 0) else { return vec![] };
        let Ok(Some(value)) = int0(group(t, &m, 2)) else { return vec![] };
        stored.push((group(t, &m, 1).to_vec(), value));
    }
    if stored.iter().any(|x| x.0 != stored[0].0) || stored.iter().map(|x| x.1).collect::<BTreeSet<_>>().len() != stored.len() {
        return vec![];
    }
    let Some(run) = runs.iter().max_by_key(|r| stored.iter().filter(|x| r.contains(&x.1)).count()) else { return vec![] };
    let mut placed: Vec<usize> = (0..stored.len()).filter(|&i| run.contains(&stored[i].1)).collect();
    if placed.len() < 2 {
        return vec![];
    }
    placed.sort_by_key(|&i| run.iter().position(|&v| v == stored[i].1));
    let others: Vec<usize> = (0..stored.len()).filter(|i| !placed.contains(i)).collect();
    let mut orders = vec![[others.clone(), placed.clone()].concat()];
    if !others.is_empty() {
        orders.push([placed, others].concat());
    }
    orders
}

/// A Thumb jump table read from the listing: the addresses by index, the value index 0 stands for, and the address an
/// index past the table goes to.
struct ThumbTable {
    targets: Vec<i128>,
    base: i128,
    beyond: Option<i128>,
}

fn thumb_tables(asm: &[char]) -> Vec<ThumbTable> {
    let text: String = asm.iter().collect();
    let hex = |w: &str| i128::from_str_radix(w.trim_start_matches("0x").trim_start_matches("0X"), 16).ok();
    let immediate = |w: Option<&&str>| -> Option<i128> {
        let w = w?.strip_prefix('#')?;
        if w.starts_with("0x") || w.starts_with("0X") { hex(w) } else { w.parse().ok() }
    };
    // a label the listing makes from an address: `_080038E8`
    let label = |w: &str| w.strip_prefix('_').filter(|h| h.len() == 8).and_then(hex);
    let mut out = vec![];
    let (mut count, mut base, mut beyond): (Option<i128>, i128, Option<i128>) = (None, 0, None);
    let mut reading: Option<(usize, Vec<i128>, Vec<i128>)> = None; // entries wanted, bytes not yet a word, words
    for line in text.lines() {
        let code = line.split('@').next().unwrap_or("").replace(',', " ");
        let words: Vec<&str> = code.split_whitespace().collect();
        let Some(&op) = words.first() else { continue };
        if let Some((wanted, bytes, entries)) = reading.as_mut() {
            let mut data = op.ends_with(':') || op.starts_with(".align");
            if op == ".byte" {
                data = true;
                bytes.extend(words[1..].iter().filter_map(|w| hex(w)));
                while bytes.len() >= 4 {
                    entries.push(bytes.drain(..4).enumerate().map(|(i, b)| b << (8 * i)).sum());
                }
            } else if op == ".4byte" || op == ".word" {
                data = true;
                entries.extend(words[1..].iter().filter_map(|w| label(w).or_else(|| hex(w))));
            }
            if entries.len() >= *wanted {
                entries.truncate(*wanted);
                // every entry is a halfword's address close to the others, or these bytes are no table
                let near = entries.iter().max().zip(entries.iter().min()).is_some_and(|(a, b)| a - b < 0x8000 && *b > 0x10000);
                if near && entries.iter().all(|e| e % 2 == 0) {
                    out.push(ThumbTable { targets: std::mem::take(entries), base, beyond });
                }
            } else if data {
                continue;
            }
            reading = None;
            (count, base, beyond) = (None, 0, None);
        }
        if op.ends_with(':') || op == "bl" {
            (count, base, beyond) = (None, 0, None);
        } else if op == "subs" || op == "sub" {
            base = immediate(words.last()).unwrap_or(0);
        } else if op == "cmp" {
            count = immediate(words.last()).map(|n| n + 1);
        } else if op == "bhi" {
            beyond = words.get(1).and_then(|w| label(w));
        } else if op == "mov" && words.get(1) == Some(&"pc") {
            if let Some(n) = count.filter(|n| (2..=512).contains(n)) {
                reading = Some((n as usize, vec![], vec![]));
            }
        }
    }
    out
}

/// The arms in the order of their code in the target, by the first jump table that has every case (`None`: none has, or
/// they are in that order).
fn table_order(groups: &[Group], texts: &[Text], tables: &[ThumbTable]) -> Option<Vec<usize>> {
    // an arm that runs off the switch's end can't stand before another
    let leaves = re(r"\b(?:break|continue|return\b[^;]*|goto\s+\w+)\s*;[\s}]*$");
    if leaves.search(texts.last()?, 0).is_none() {
        return None;
    }
    let addresses = tables.iter().find_map(|table| {
        groups
            .iter()
            .map(|g| {
                g.2.iter()
                    .map(|v| match v {
                        Some(v) => usize::try_from(v - table.base).ok().and_then(|i| table.targets.get(i).copied()),
                        None => table.beyond,
                    })
                    .collect::<Option<Vec<i128>>>()
                    .and_then(|a| a.into_iter().min())
            })
            .collect::<Option<Vec<i128>>>()
    })?;
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&i| addresses[i]);
    order.iter().enumerate().any(|(i, &k)| i != k).then_some(order)
}

fn variants_r(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Ok(vec![]) };
    if re(r"\bgoto\s*\*").search(&clean[opening..end], 0).is_some() {
        return Ok(vec![]);
    }
    let mut jumps: Jumps = BTreeMap::new();
    for j in finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), &clean, opening, end) {
        jumps.entry(group(&clean, &j, 1).to_vec()).or_default().push(j[0].unwrap());
    }
    let (mut empty, mut labelled, mut result): (Vec<(Text, Text)>, Vec<(usize, bool, Text)>, Vec<(Text, Text)>) = (vec![], vec![], vec![]);
    let mut last: Vec<Text> = vec![];
    let lower_targets = lower_empty_targets(asm)?;
    let region = &clean[opening..end];
    let tables = thumb_tables(asm);
    for hit in finditer(&re(r"\bswitch\s*\("), region, 0, region.len()) {
        let paren = opening + hit[1].unwrap() - 1;
        let Some(after) = close(&clean, paren, '(', ')').filter(|&e| e != 0) else { continue };
        let Some(body_open) = (after..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(&clean, after, body_open)).is_empty() {
            continue;
        }
        let body_close = close(&clean, body_open, '{', '}').filter(|&e| e != 0).ok_or(())?;
        let Some(groups) = arms(&clean, body_open + 1, body_close - 1, &jumps)? else { continue };
        if groups.is_empty() {
            continue;
        }
        let texts: Vec<Text> = groups.iter().map(|g| { let mut t = rstrip_nl_space(&source[g.0..g.1]).to_vec(); t.push('\n'); t }).collect();
        for order in table_order(&groups, &texts, &tables).into_iter().chain(hoisted_orders(&texts, &hoisted_runs(asm))) {
            let first = source[..groups[0].0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let stop = source[..(body_close - 1).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let mut text = source[..first].to_vec();
            for &k in &order {
                text.extend_from_slice(&texts[k]);
            }
            text.extend_from_slice(slice_from(source, stop));
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
        if (4..=LAST_ARMS).contains(&groups.len()) {
            let first = source[..groups[0].0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let stop = source[..(body_close - 1).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            // (an arm on the line of the switch's own braces isn't moved: whole lines are)
            let whole = strip(slice(&clean, body_open + 1, groups[0].0)).is_empty() && first > body_open && stop >= groups[groups.len() - 1].0;
            for k in (0..groups.len() - 1).rev().filter(|_| whole) {
                let mut text = source[..first].to_vec();
                for i in (0..groups.len()).filter(|&i| i != k).chain([k]) {
                    text.extend_from_slice(&texts[i]);
                }
                text.extend_from_slice(slice_from(source, stop));
                if !last.contains(&text) {
                    last.push(text);
                }
            }
        }
        if groups.len() > 4 {
            continue;
        }
        let line0 = source[..groups[0].0].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent: Text = source[line0..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let known: Vec<i128> = groups.iter().flat_map(|g| g.2.iter().flatten().copied()).collect();
        let all_known = groups.iter().all(|g| g.2.iter().all(|v| v.is_some()));
        let extra: Option<Text> = if !known.is_empty() && all_known {
            let m = known.iter().max().unwrap().checked_add(1).ok_or(())?;
            let i: String = indent.iter().collect();
            Some(cs(&format!("{i}case {m}:\n{i}    break;\n")))
        } else {
            None
        };
        let n = groups.len();
        let original: Vec<usize> = (0..n).collect();
        let orders: Vec<Vec<usize>> = permutations(n).into_iter().filter(|o| *o != original).collect();
        let has_local_label = finditer(&re_m(NAMED_LABEL), &clean, groups[0].0, groups[n - 1].1).iter().any(|m| group(&clean, m, 1) != cs("default").as_slice());
        let mut candidates: Vec<Vec<Text>> = vec![];
        let sequence: Vec<Vec<usize>> = if has_local_label { orders.iter().cloned().chain(std::iter::once(original.clone())).collect() } else { std::iter::once(original.clone()).chain(orders.iter().cloned()).collect() };
        for order in sequence {
            let arms_: Vec<Text> = order.iter().map(|&k| texts[k].clone()).collect();
            if order != original {
                candidates.push(arms_.clone());
            }
            if let Some(e) = &extra {
                let mut a = arms_.clone();
                a.push(e.clone());
                candidates.push(a);
            }
        }
        let start = line0;
        let values: Vec<Vec<Option<i128>>> = groups.iter().map(|g| g.2.clone()).collect();
        let lower = lower_empty_case(&clean, opening, paren + 1, after - 1, &values, &lower_targets)?;
        if let Some(lw) = lower {
            if strip(slice(&clean, body_open + 1, groups[0].0)).is_empty() {
                let mut text = source[..start.min(source.len())].to_vec();
                let i: String = indent.iter().collect();
                text.extend(cs(&format!("{i}case {lw}: break;\n")));
                text.extend_from_slice(slice_from(source, start));
                empty.push((cs(LOWER_EMPTY_FAMILY), text));
            }
        }
        let stop = source[..(body_close - 1).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        for arms_ in candidates.into_iter().take(LIMIT) {
            let mut text = source[..start.min(source.len())].to_vec();
            for a in &arms_ {
                text.extend_from_slice(a);
            }
            text.extend_from_slice(slice_from(source, stop));
            if text == source {
                continue;
            }
            if has_local_label {
                labelled.push((n, arms_.len() > n, text));
            } else if !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    labelled.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let mut choices: Vec<Text> = vec![];
    for (_, _, t) in labelled {
        if !choices.contains(&t) {
            choices.push(t);
        }
    }
    let mut out: Vec<(Text, Text)> = empty.into_iter().take(3).collect();
    out.extend(choices.into_iter().take(LIMIT).map(|t| (cs(LOCAL_LABEL_FAMILY), t)));
    out.extend(result);
    let last: Vec<(Text, Text)> = last.into_iter().filter(|t| !out.iter().any(|o| o.1 == *t)).map(|t| (cs(FAMILY), t)).collect();
    out.extend(last);
    Ok(out)
}

/// `variants(source, name, asm='')`; `None`: Python raises or the literal is huge.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    variants_r(source, name, asm).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_case_order_repairs.variants" => {
            if a.len() != 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(v) => Some(list(&v, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
                None => Some("ni".into()),
            }
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused(m: &[Option<usize>]) -> (usize, usize) {
    span(m, 0)
}

#[cfg(test)]
mod hoisted_order_tests {
    #[test]
    fn seven_arms_take_the_order_of_the_hoisted_constants() {
        let src = "void f(int *p) {\n    switch (*p) {\n    case 10: p[1] = 0; break;\n    case 20: p[1] = 2; break;\n    case 30: p[1] = 1; break;\n    case 40: p[1] = 3; break;\n    case 50: p[1] = 4; break;\n    }\n}\n";
        let asm = "addiu $s5, $zero, 0x1\naddiu $s4, $zero, 0x2\naddiu $s3, $zero, 0x3\naddiu $s2, $zero, 0x4\n.L1:\n";
        let out = super::variants(&super::cs(src), &super::cs("f"), &super::cs(asm)).unwrap();
        let first: String = out[0].1.iter().collect();
        let at = |s: &str| first.find(s).unwrap();
        assert!(at("case 10") < at("case 30") && at("case 30") < at("case 20") && at("case 20") < at("case 40"));
    }
    #[test]
    fn each_arm_of_a_longer_switch_is_moved_last() {
        let arm = |v: i32| format!("    case {v}:\n        switch (q) {{\n        case 0:\n            g({v});\n            break;\n        }}\n        break;\n");
        let build = |order: &[i32]| format!("void f(int x, int q) {{\n    switch (x) {{\n{}    }}\n    h();\n}}\n", order.iter().map(|&v| arm(v)).collect::<String>());
        let run = |src: &str| -> Vec<(String, String)> {
            super::variants(&super::cs(src), &super::cs("f"), &[]).unwrap().iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
        };
        let got: Vec<String> = run(&build(&[1, 2, 3, 4, 5])).into_iter().map(|c| c.1).collect();
        assert_eq!(got, vec![build(&[1, 2, 3, 5, 4]), build(&[1, 2, 4, 5, 3]), build(&[1, 3, 4, 5, 2]), build(&[2, 3, 4, 5, 1])]);
        // an arm that falls into the next one keeps its place, and so do all
        let falls = build(&[1, 2, 3, 4, 5]).replacen("        }\n        break;\n    case 3", "        }\n    case 3", 1);
        assert!(run(&falls).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(u32 key) {\n    switch (key) {\n    case 0:\n        a();\n        break;\n    case 1:\n        b();\n        break;\n    case 2:\n        c();\n        break;\n    case 3:\n        d();\n        break;\n    case 4:\n        return;\n    }\n    e();\n}\n";

    fn first_order(asm: &str) -> Option<Vec<char>> {
        let made = variants(&cs(SOURCE), &cs("f"), &cs(asm)).unwrap();
        made.first().map(|(_, t)| {
            let text: String = t.iter().collect();
            text.split("case ").skip(1).map(|p| p.chars().next().unwrap()).collect()
        })
    }

    #[test]
    fn arms_follow_the_addresses_of_a_thumb_jump_table() {
        let head = "f:\n\tcmp r4, #0x04\n\tbhi _08001060\n\tldr r2, _08001080 @ =0x08001010\n\tlsls r3, r4, #0x02\n\tldr r3, [r3, r2]\n\tmov pc, r3\n";
        // arms at 0x1030, 0x1040, 0x1024, 0x1050, 0x1038
        let bytes = "\t.byte 0x30, 0x10, 0x00, 0x08, 0x40, 0x10, 0x00, 0x08, 0x24, 0x10, 0x00, 0x08\n\t.byte 0x50, 0x10, 0x00, 0x08, 0x38, 0x10, 0x00, 0x08, 0x40, 0x4A\n";
        let words = "_08001010:\n\t.4byte _08001030\n\t.4byte _08001040\n\t.4byte _08001024\n\t.4byte _08001050\n\t.4byte _08001038\n_08001024:\n\tbl c\n";
        for table in [bytes, words] {
            assert_eq!(first_order(&format!("{head}{table}")), Some(vec!['2', '0', '4', '1', '3']), "{table}");
        }
        // no table: the first child is an arm moved to the end, as before
        assert_eq!(first_order("f:\n\tbx lr\n"), Some(vec!['0', '1', '2', '4', '3']));
        // bytes that are no addresses
        assert_eq!(first_order(&format!("{head}\t.byte {}\n", ["0xFF"; 20].join(", "))), Some(vec!['0', '1', '2', '4', '3']));
    }
}
