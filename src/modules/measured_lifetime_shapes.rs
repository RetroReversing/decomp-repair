//! measured_lifetime_shapes.py: measured MIPS changes to return, call setup and local lifetimes.
//! Public Python-named function: `variants(source, name, header, toolchain, rows)`. `Err(())` is where Python raises
//! (a literal beyond `i128` in `integer`) or where `mips.normalized_integer_lines` hands back; `dispatch` answers `ni`.
use super::csource::blank;
use super::integer_repair_support::{calls, edit, integer, split_args, view, View, IDENT, INTEGER, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, find_text, finditer, group, py_int, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::escape;

type Text = Vec<char>;
/// A diff row: (marker, wanted line, actual line).
pub type Row = (Text, Text, Text);
type R<T> = Result<T, ()>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(name: &[char]) -> String {
    escape(name).iter().collect()
}

/// `re.fullmatch(pattern, text)`: the captures.
fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!("(?:{pattern})\\Z")).match_at(text, 0)
}

/// `mips_regions.CONDITIONAL | JUMPS | CALLS`.
fn transfer(op: &str) -> bool {
    const OPS: &str = "beq bne beqz bnez bgtz blez bltz bgez beql bnel beqzl bnezl bgtzl blezl bltzl bgezl bc1t bc1f bc1tl bc1fl b j jr jal jalr bal bgezal bltzal bgezall bltzall";
    OPS.split(' ').any(|x| x == op)
}

/// `_function`: the view with `end` set from the body's closing brace.
fn function(source: &[char], name: &[char]) -> Option<View> {
    let mut part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0)?;
    part.end = end;
    Some(part)
}

fn guarded_return(source: &[char], name: &[char], rows: &[Row], change: &(usize, Text, Text)) -> Option<Text> {
    let (index, want, have) = change;
    let branch = r"(b(?:eq|ne)z \$[vtas][0-9]), (0x[0-9a-fA-F]+)";
    let target = full(branch, want)?;
    let actual = full(branch, have)?;
    if group(want, &target, 1) != group(have, &actual, 1) {
        return None;
    }
    let at = py_int(&group(want, &target, 2)[2..], 16);
    let copy = py_int(&group(have, &actual, 2)[2..], 16);
    // a literal beyond i128 cannot index the rows: Python answers None too
    let (at, copy) = (at? as usize, copy? as usize);
    if at != copy + 4 || copy % 4 != 0 || !(index + 1 < copy / 4 && copy / 4 < at / 4 && at / 4 < rows.len())
        || full(r"move \$v0, \$s[0-7]", &rows[copy / 4].1).is_none()
        || full(r"lw \$ra, .+\(\$sp\)", &rows[at / 4].1).is_none()
    {
        return None;
    }
    let part = function(source, name)?;
    let body = part.body();
    let tail = re_m(&format!(r"^([ \t]*)}}[ \t]*\n[ \t]*return\s+({IDENT});\s*$")).search(body, 0)?;
    let guard = re_m(r"^[ \t]*if\s*\(").search(body, 0)?;
    let start = part.opening + 1;
    let condition = close(&part.clean, start + guard[1].unwrap() - 1, '(', ')').filter(|&c| c != 0)?;
    let opening = re(r"\s*\{").match_at(slice_from(&part.clean, condition), 0)?;
    let brace = condition + opening[1].unwrap() - 1;
    if close(&part.clean, brace, '{', '}') != Some(start + tail[3].unwrap() + 1) {
        return None;
    }
    if re(r"\b(?:goto|return)\b").search(slice(body, 0, tail[0].unwrap()), 0).is_some() {
        return None;
    }
    let local = group(body, &tail, 2).to_vec();
    let l = esc(&local);
    let before = slice(&part.clean, start, brace);
    let inside = slice(&part.clean, brace + 1, start + tail[0].unwrap());
    if finditer(&re(&format!(r"\b{l}\b")), before, 0, before.len()).len() != 1
        || re(&format!(r"\b{INTEGER}\s+{l}\s*;")).search(before, 0).is_none()
        || re_m(&format!(r"^\s*{l}\s*=\s*{IDENT}\s*\(")).search(inside, 0).is_none()
        || re(&format!(r"(?:(?&)\s*{l}\b|\b{INTEGER}\s+{l}\b)")).search(inside, 0).is_some()
    {
        return None;
    }
    let first_return = re_m(r"^([ \t]+)\S").search(inside, 0)?;
    let replacement = chars(&format!(
        "{}return {};\n{}}}\n",
        string(group(inside, &first_return, 1)),
        string(&local),
        string(group(body, &tail, 1))
    ));
    Some(edit(source, &[(start + tail[0].unwrap(), start + tail[1].unwrap(), replacement)]))
}

fn post_call_reset(source: &[char], name: &[char], rows: &[Row], changes: &[(usize, Text, Text)]) -> Option<Text> {
    let (first, setup, previous) = &changes[0];
    let (second, clear, current) = &changes[1];
    if *second != first + 1
        || setup != current
        || clear != previous
        || full(r"move \$a0, \$s[0-7]", setup).is_none()
        || full(r"move \$s[0-7], \$zero", clear).is_none()
    {
        return None;
    }
    let jal = format!(r"jal {IDENT}");
    let call_at = (second + 1..rows.len().min(second + 4)).find(|&i| full(&jal, &rows[i].1).is_some())?;
    for i in second + 1..call_at {
        let line = string(&rows[i].1);
        if transfer(line.split(' ').next().unwrap()) {
            return None;
        }
    }
    let callee_line = string(&rows[call_at].1);
    let name_at_call = callee_line.split_whitespace().nth(1)?.to_string();
    let part = function(source, name)?;
    if calls(&part, &chars(&name_at_call)).len() != 1 {
        return None;
    }
    let body = part.body();
    let call_statement = re_m(&format!(r"^[ \t]*(?:M2C_FIELD\([^;\n]+?\)|{IDENT})\s*=\s*{name_at_call}\([^;\n]+\);"));
    let call = call_statement.search(body, 0)?;
    let resets = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*0;[ \t]*\n"));
    let mut valid = vec![];
    let call_start = call[0].unwrap();
    let call_end = call[1].unwrap();
    for reset in finditer(&resets, body, 0, call_start) {
        let local = esc(group(body, &reset, 1));
        let prefix = &body[..reset[0].unwrap()];
        let preparation = &body[reset[1].unwrap()..call_end];
        let last = rstrip(prefix).last().copied();
        let word = re(&format!(r"\b{local}\b"));
        if matches!(last, Some(';') | Some('{'))
            && re(r"\bgoto\b").search(prefix, 0).is_none()
            && word.search(preparation, 0).is_none()
            && full(&format!(r"(?:[ \t]*{IDENT}\s*=[^;{{}}\n]+;\s*){{0,2}}"), slice(body, reset[1].unwrap(), call_start)).is_some()
            && finditer(&word, prefix, 0, prefix.len()).len() == 1
            && re(&format!(r"\b{INTEGER}\s+{local}\s*;")).search(prefix, 0).is_some()
        {
            valid.push(reset);
        }
    }
    if valid.len() != 1 {
        return None;
    }
    let reset = &valid[0];
    let at = part.opening + 1;
    let moved = format!("\n{}", string(rstrip(slice(source, at + reset[0].unwrap(), at + reset[1].unwrap()))));
    Some(edit(
        source,
        &[(at + reset[0].unwrap(), at + reset[1].unwrap(), vec![]), (at + call_end, at + call_end, chars(&moved))],
    ))
}

fn float_carrier(source: &[char], name: &[char], changes: &[(usize, Text, Text)]) -> Option<Text> {
    let (_, conversion, actual) = &changes[0];
    let registers = full(r"cvt\.s\.d (\$f[0-9]+), (\$f[0-9]+)", conversion)?;
    let keep = string(group(conversion, &registers, 1));
    let reuse = string(group(conversion, &registers, 2));
    if keep == reuse || string(actual) != format!("cvt.s.d {reuse}, {reuse}") {
        return None;
    }
    let (_, constant, loaded) = &changes[1];
    let (_, store, stored) = &changes[2];
    let store_s = string(store);
    // `store.replace(keep + ',', reuse + ',', 1)`
    let needle = chars(&format!("{keep},"));
    let replaced = match find_text(store, &needle, 0) {
        Some(at) => {
            let mut t = store[..at].to_vec();
            t.extend(chars(&format!("{reuse},")));
            t.extend_from_slice(&store[at + needle.len()..]);
            t
        }
        None => store.clone(),
    };
    if string(constant) != format!("mtc1 $at, {keep}")
        || string(loaded) != format!("mtc1 $at, {reuse}")
        || !store_s.starts_with(&format!("swc1 {keep}, "))
        || *stored != replaced
    {
        return None;
    }
    let part = function(source, name)?;
    let (narrow, wide) = (r"(?:f32|float)", r"(?:f64|double)");
    let pattern = format!(
        r"\s*{narrow}\s+({IDENT});\s*({wide}\s+({IDENT});)\s*\3\s*=\s*\(\s*{wide}\s*\)\s*\*\s*({IDENT});\s*if\s*\(\s*\3\s*<\s*{IDENT}\s*\)\s*{{\s*\1\s*=\s*\(\s*{narrow}\s*\)\s*\(\s*\3\s*\+\s*{IDENT}\s*\);\s*}}\s*else\s*{{\s*\1\s*=\s*1\.0[fF];\s*}}\s*\*\s*\4\s*=\s*\1;\s*"
    );
    // groups: 1 result, 2 decl, 3 temp (inside decl), 4 pointer: the numbers of the Python's named groups
    let body = part.body();
    let m = full(&pattern, body)?;
    let result = group(body, &m, 1).to_vec();
    let temp = group(body, &m, 3).to_vec();
    let pointer = group(body, &m, 4).to_vec();
    if temp == result || temp == pointer {
        return None;
    }
    let signature = slice(&part.clean, 0, part.opening);
    let sig_re = re(&format!(r"\b{}\s*\([^()]*\b{narrow}\s*\*\s*{}\b[^()]*\)\s*$", esc(name), esc(&pointer)));
    sig_re.search(signature, 0)?;
    let start = part.opening + 1;
    let decl = span(&m, 2);
    let trailing = slice_from(body, decl.1);
    let hits = finditer(&re(&format!(r"\b{}\b", esc(&temp))), trailing, 0, trailing.len());
    if hits.len() != 3 {
        return None;
    }
    let mut edits: Vec<Edit> = vec![(start + decl.0, start + decl.1, vec![])];
    for h in &hits {
        edits.push((start + decl.1 + h[0].unwrap(), start + decl.1 + h[1].unwrap(), result.clone()));
    }
    Some(edit(source, &edits))
}

fn short_call(source: &[char], name: &[char], header: &[char], rows: &[Row], changes: &[(usize, Text, Text)]) -> R<Option<Text>> {
    let (first, want, have) = &changes[0];
    let (last, offset, actual) = &changes[1];
    let Some(delta) = full(&format!(r"addiu \$a1, \$a3, ({NUMBER})"), offset) else { return Ok(None) };
    if string(want) != "move $a3, $a0" || string(have) != "move $a2, $a0" {
        return Ok(None);
    }
    let delta_text = group(offset, &delta, 1).to_vec();
    if string(actual) != format!("addiu $a1, $a2, {}", string(&delta_text)) || !(*first + 2 < *last) {
        return Ok(None);
    }
    if string(&rows[last - 2].1) != "move $a0, $a1" {
        return Ok(None);
    }
    let Some(callee_m) = full(&format!(r"jal ({IDENT})"), &rows[last - 1].1) else { return Ok(None) };
    let callee = group(&rows[last - 1].1, &callee_m, 1).to_vec();
    let c = esc(&callee);
    if rows.len() > 12
        || rows.iter().filter(|r| string(&r.1).starts_with("jal ") || string(&r.1).starts_with("jalr ")).count() != 1
        || rows[first + 1..last - 2].iter().any(|r| full(r"sw \$ra, .+\(\$sp\)", &r.1).is_none())
        || re(&format!(r"\b{c}\s*\(")).search(&blank(header), 0).is_some()
    {
        return Ok(None);
    }
    let Some(part) = function(source, name) else { return Ok(None) };
    let sig_text = slice(&part.clean, 0, part.opening);
    let Some(signature) = re(&format!(
        r"\b{}\s*\(\s*(?:{INTEGER}|M2C_UNK)\s+({IDENT}),\s*(?:{INTEGER}|M2C_UNK)\s+({IDENT})\s*\)\s*$",
        esc(name)
    ))
    .search(sig_text, 0) else {
        return Ok(None);
    };
    let a = esc(group(sig_text, &signature, 1));
    let b = esc(group(sig_text, &signature, 2));
    let body = part.body();
    let body_m = full(&format!(r"\s*{c}\s*\(\s*{b}\s*,\s*{a}\s*\+\s*({NUMBER})(\s*,\s*{a})\s*\);\s*"), body);
    let head = slice(source, 0, part.opening);
    let prototype = re_m(&format!(
        r"^[ \t]*(?:{INTEGER}|M2C_UNK|void)\s+{c}\s*\(([^()]+)\);[ \t]*/\* extern \*/"
    ))
    .search(head, 0);
    let (Some(body_m), Some(prototype)) = (body_m, prototype) else { return Ok(None) };
    let left = integer(group(body, &body_m, 1)).ok_or(())?;
    let right = integer(&delta_text).ok_or(())?;
    if left != right {
        return Ok(None);
    }
    let params_text = group(head, &prototype, 1);
    let params = split_args(params_text);
    if params.len() != 3 || !params.iter().all(|&(s, e)| full(&format!(r"\s*(?:{INTEGER}|M2C_UNK)\s*"), slice(params_text, s, e)).is_some()) {
        return Ok(None);
    }
    let at = part.opening + 1;
    let drop = span(&body_m, 2);
    let proto = span(&prototype, 1);
    Ok(Some(edit(source, &[(at + drop.0, at + drop.1, vec![]), (proto.0 + params[1].1, proto.1, vec![])])))
}

fn split_update_base(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> R<Option<Text>> {
    if rows.len() != 13 || !rows[1].2.is_empty() {
        return Ok(None);
    }
    let lefts: Vec<Text> = rows.iter().map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts).ok_or(())?;
    let old = normalized_integer_lines(&rights).ok_or(())?;
    let joined: Text = target.join(&'\n');
    let update = r"addiu \$sp, \$sp, -8\nmove \$a3, \$a0\nlw \$a2, (\d+)\(\$a3\)\naddiu \$t6, \$a2, 1\nsw \$t6, \1\(\$a3\)\nsll \$t7, \$a2, 2\naddu \$t8, \$a0, \$t7\nsw \$a1, \d+\(\$t8\)\nb \.L28\nnop\naddiu \$sp, \$sp, 8\njr \$ra\nnop";
    if full(update, &joined).is_none() {
        return Ok(None);
    }
    let swap = |t: &Text| chars(&string(t).replace("$a3", "$a0"));
    let mut expected: Vec<Text> = vec![target[0].clone(), vec![], swap(&target[2]), target[3].clone(), swap(&target[4])];
    expected.extend_from_slice(&target[5..8]);
    expected.push(chars("b .L24"));
    expected.extend_from_slice(&target[9..]);
    let alias = "__repair_counter_base";
    let alias_chars = chars(alias);
    if old != expected || find_text(source, &alias_chars, 0).is_some() || find_text(header, &alias_chars, 0).is_some() {
        return Ok(None);
    }
    let Some(part) = function(source, name) else { return Ok(None) };
    let sig_text = slice(&part.clean, 0, part.opening);
    let Some(sig) = re(&format!(
        r"\bvoid\s+{}\s*\(\s*({IDENT})\s*\*\s*({IDENT}),\s*{IDENT}\s*\*\s*({IDENT})\s*\)\s*$",
        esc(name)
    ))
    .search(sig_text, 0) else {
        return Ok(None);
    };
    let kind = string(group(sig_text, &sig, 1));
    let base = group(sig_text, &sig, 2).to_vec();
    let element = group(sig_text, &sig, 3).to_vec();
    let (b, e) = (esc(&base), esc(&element));
    let body = part.body();
    let pattern = format!(
        r"\s*register\s+s32\s+({IDENT});(\s*)\1\s*=\s*({b})->({IDENT});\s*({b})->\4\s*=\s*\1\s*\+\s*1;\s*{b}->({IDENT})\[\1\]\s*=\s*{e};\s*"
    );
    let Some(m) = full(&pattern, body) else { return Ok(None) };
    let mut names = vec![base.clone(), element.clone(), group(body, &m, 1).to_vec(), group(body, &m, 4).to_vec(), group(body, &m, 6).to_vec()];
    names.sort();
    names.dedup();
    if names.len() != 5 {
        return Ok(None);
    }
    let start = part.opening + 1;
    let (gap, read, write) = (span(&m, 2), span(&m, 3), span(&m, 5));
    let base_s = string(&base);
    Ok(Some(edit(
        source,
        &[
            (start + gap.0, start + gap.0, chars(&format!("\n    register {kind} *{alias} = {base_s};"))),
            (start + read.0, start + read.1, alias_chars.clone()),
            (start + write.0, start + write.1, alias_chars),
        ],
    )))
}

/// `variants(source, name, header, toolchain, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], toolchain: &[char], rows: &[Row]) -> R<Vec<(String, Text)>> {
    let tc = string(toolchain);
    if !(tc.starts_with("gcc-2.7.2-kmc") || tc.starts_with("ido-7.1")) {
        return Ok(vec![]);
    }
    let changes: Vec<(usize, Text, Text)> =
        rows.iter().enumerate().filter(|(_, r)| r.0 != [' ']).map(|(i, r)| (i, r.1.clone(), r.2.clone())).collect();
    let ido = tc.starts_with("ido-7.1");
    if ido && changes.len() == 4 {
        return Ok(match split_update_base(source, name, header, rows)? {
            Some(c) => vec![("ido_split_counter_update_base".to_string(), c)],
            None => vec![],
        });
    }
    if !(1..=3).contains(&changes.len()) || changes.iter().any(|(_, w, h)| w.is_empty() || h.is_empty()) {
        return Ok(vec![]);
    }
    let (family, candidate) = if ido && changes.len() == 2 {
        ("drop_duplicate_call_argument", short_call(source, name, header, rows, &changes)?)
    } else if !tc.starts_with("gcc-2.7.2-kmc") {
        return Ok(vec![]);
    } else if changes.len() == 1 {
        ("guarded_local_return", guarded_return(source, name, rows, &changes[0]))
    } else if changes.len() == 2 {
        ("post_call_index_reset", post_call_reset(source, name, rows, &changes))
    } else {
        ("float_branch_carrier", float_carrier(source, name, &changes))
    };
    Ok(match candidate {
        Some(c) => vec![(family.to_string(), c)],
        None => vec![],
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_lifetime_shapes.variants" => {
            let rows: Vec<Row> = items(a[4]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &rows) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            })
        }
        _ => None,
    }
}
