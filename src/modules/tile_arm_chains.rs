//! tile_arm_chains.py: a table-lookup function with one arm per kind of cell, rewritten for KMC GCC 2.7.2 (`variants`, and each
//! family: `bank_index_first(source, name, scope)`, `bank_arm_scope`, `table_arm_scope`, `shared_return_split`, `label_run_copy`,
//! `dead_local_reuse`, `byte_entry_copy`, `load_shift_split(source, name)`, `zero_arm_inversion`).
//! A function found without a `{` (an include stub) makes Python slice from -1, which finds nothing in every family: no children.
//! A declaration line the Python's `re.search(...).end()` would raise on is handed back (`ni`).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, close_paren, finditer, group, negate, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::strip;
use super::cs;

const LIMIT: usize = 40;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

type Out = Vec<(&'static str, Text)>;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn pat(p: &str) -> String {
    let index = format!(r"(?:\(\s*{IDENT}\s*&\s*{NUM}\s*\)|{IDENT})");
    p.replace("@X@", &index).replace("@I@", IDENT).replace("@N@", NUM)
}

fn bank_re() -> crate::pyre::Regex {
    re(&pat(r"(@I@)\s*=\s*\(\s*(@X@)\s*\*\s*(@N@)\s*\)\s*\+\s*\(\s*\(\s*(@I@)\s*\*\s*(@N@)\s*\)\s*\+\s*(@I@)\s*\)([^;{}]*);"))
}

fn table_re() -> crate::pyre::Regex {
    re(&pat(r"(@I@)\s*=\s*\(\s*(@X@)\s*\*\s*(@N@)\s*\)\s*\+\s*(@I@)([^;{}()]*(?:\([^;{}]*\)[^;{}()]*)*);"))
}

fn tables(source: &[char]) -> Vec<Text> {
    let clean = blank(source);
    re(&format!(r"\b{IDENT}\s+({IDENT})\s*\[[^\]]*\]\s*;")).find_all(&clean).iter().map(|m| group(&clean, m, 1).to_vec()).collect()
}

fn span_of(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&clean[span.0..span.1], 0).is_some() {
        return None;
    }
    Some(span)
}

/// The `{` of the function (`clean.find('{', start, end)`); `None` for a stub (Python then slices from -1 and finds nothing).
fn opening_of(clean: &[char], span: (usize, usize)) -> Option<usize> {
    clean[span.0..span.1].iter().position(|&c| c == '{').map(|p| p + span.0)
}

fn tail_text(t: &[char]) -> Text {
    let t = strip(t);
    if t.is_empty() { vec![] } else { cat(&[&cs(" "), t]) }
}

fn splice(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    let mut s = source.to_vec();
    for (a, b, t) in sorted {
        s = cat(&[&s[..a], &t, &s[b..]]);
    }
    s
}

fn bank_index_first(source: &[char], name: &[char], scope: bool) -> Option<Text> {
    let span = span_of(source, name)?;
    let clean = blank(source);
    let tabs = tables(source);
    let (start, end) = span;
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&bank_re(), &clean, start, end) {
        let (lhs, idx_c, row, sym) = (group(&clean, &hit, 1), group(&clean, &hit, 2), group(&clean, &hit, 4), group(&clean, &hit, 6));
        let _ = idx_c;
        if !tabs.iter().any(|t| t[..] == *sym) || row == lhs {
            continue;
        }
        let tail = tail_text(&source[hit[14].unwrap()..hit[15].unwrap()]);
        let idx = &source[hit[4].unwrap()..hit[5].unwrap()];
        let (k1, k2) = (group(&clean, &hit, 3), group(&clean, &hit, 5));
        let weight = if scope {
            cat(&[&cs("do { bank = bp + "), row, &cs(" * "), k2, &cs("; } while (0);")])
        } else {
            cat(&[&cs("bank = bp + "), row, &cs(" * "), k2, &cs(";")])
        };
        let text = cat(&[&cs("{ u8 *bp = "), sym, &cs("; u8 *bank; "), &weight, &cs(" "), lhs, &cs(" = (u8 *)("), idx, &cs(" * "), k1, &cs(") + (int)bank"), &tail, &cs("; }")]);
        edits.push((hit[0].unwrap(), hit[1].unwrap(), text));
    }
    for hit in finditer(&table_re(), &clean, start, end) {
        let (lhs, k1, sym) = (group(&clean, &hit, 1), group(&clean, &hit, 3), group(&clean, &hit, 4));
        if !tabs.iter().any(|t| t[..] == *sym) || edits.iter().any(|e| e.0 <= hit[0].unwrap() && hit[0].unwrap() < e.1) {
            continue;
        }
        let tail = tail_text(&source[hit[10].unwrap()..hit[11].unwrap()]);
        let idx = &source[hit[4].unwrap()..hit[5].unwrap()];
        let text = cat(&[&cs("{ u8 *bp = "), sym, &cs("; "), lhs, &cs(" = bp + "), idx, &cs(" * "), k1, &tail, &cs("; }")]);
        edits.push((hit[0].unwrap(), hit[1].unwrap(), text));
    }
    if edits.is_empty() {
        return None;
    }
    Some(splice(source, &edits))
}

fn bank_arm_scope(source: &[char], name: &[char]) -> Out {
    let Some(span) = span_of(source, name) else { return vec![] };
    let p = pat(r"\{ u8 \*bp = (@I@); u8 \*bank; (do \{ bank = bp \+ (@I@) \* (@N@); \} while \(0\);|bank = bp \+ (@I@) \* (@N@);) ([A-Za-z_]\w* = \(u8 \*\)\([^;]*\) \+ \(int\)bank[^;]*;) \}");
    let mut out = vec![];
    for hit in finditer(&re(&p), source, span.0, span.1) {
        let scoped = hit[6].is_some();
        let (row, k2) = if scoped { (group(source, &hit, 3), group(source, &hit, 4)) } else { (group(source, &hit, 5), group(source, &hit, 6)) };
        let weight = if scoped {
            cat(&[&cs("bank = bp + "), row, &cs(" * "), k2, &cs(";")])
        } else {
            cat(&[&cs("do { bank = bp + "), row, &cs(" * "), k2, &cs("; } while (0);")])
        };
        let text = cat(&[&cs("{ u8 *bp = "), group(source, &hit, 1), &cs("; u8 *bank; "), &weight, &cs(" "), group(source, &hit, 7), &cs(" }")]);
        out.push(("bank_arm_scope", cat(&[&source[..hit[0].unwrap()], &text, &source[hit[1].unwrap()..]])));
    }
    out
}

fn table_arm_scope(source: &[char], name: &[char]) -> Out {
    let Some(span) = span_of(source, name) else { return vec![] };
    let p = pat(r"\{ u8 \*bp = (@I@); (@I@) = bp \+ (@X@) \* (@N@)([^;{}]*); \}");
    let mut out = vec![];
    for hit in finditer(&re(&p), source, span.0, span.1) {
        let (sym, lhs, idx, k1, tail) = (group(source, &hit, 1), group(source, &hit, 2), group(source, &hit, 3), group(source, &hit, 4), group(source, &hit, 5));
        let mut forms: Vec<Text> = vec![];
        if !strip(tail).is_empty() {
            forms.push(cat(&[&cs("{ u8 *bp = "), sym, &cs("; u8 *sm; sm = bp + "), idx, &cs(" * "), k1, &cs("; do { "), lhs, &cs(" = sm"), tail, &cs("; } while (0); }")]));
        }
        forms.push(cat(&[&cs("{ u8 *bp = "), sym, &cs("; u32 bb; do { bb = "), idx, &cs("; } while (0); "), lhs, &cs(" = bp + bb * "), k1, tail, &cs("; }")]));
        forms.push(cat(&[&cs("{ u32 bb; u8 *bp; do { bb = "), idx, &cs("; } while (0); bp = "), sym, &cs("; "), lhs, &cs(" = bp + bb * "), k1, tail, &cs("; }")]));
        forms.push(cat(&[&cs("{ u32 bb; u8 *bp; bb = "), idx, &cs("; bp = "), sym, &cs("; "), lhs, &cs(" = bp + bb * "), k1, tail, &cs("; }")]));
        for t in forms {
            out.push(("table_arm_scope", cat(&[&source[..hit[0].unwrap()], &t, &source[hit[1].unwrap()..]])));
        }
    }
    out
}

/// `_declared_type(clean, name)`: (type spelling, end, start) of `name`'s declaration line.
fn declared_type(clean: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let p = format!(r"^[ \t]*((?:(?:unsigned|signed|struct|const)\s+)?[A-Za-z_]\w*(?:\s*\*)*)\s*\**\s*\b{}\b\s*;", esc(name));
    let hit = re_m(&p).search(clean, 0)?;
    let whole = &clean[hit[0].unwrap()..hit[1].unwrap()];
    let before = match whole.windows(name.len()).position(|w| w == name) {
        Some(p) => &whole[..p],
        None => whole,
    };
    Some((strip(before).to_vec(), hit[1].unwrap(), hit[0].unwrap()))
}

pub fn shared_return_split(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(span) = span_of(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let (_, end) = span;
    let Some(opening) = opening_of(&clean, span) else { return Ok(vec![]) };
    let region = &clean[opening..end];
    let mut out: Out = vec![];
    for label in finditer(&re(&format!(r"(?<![\w.>:])({IDENT})\s*:(?!:)\s*return\s+([^;{{}}]+);")), region, 0, region.len()) {
        let at = opening + label[0].unwrap();
        let text = group(region, &label, 1).to_vec();
        let expr = strip(group(region, &label, 2)).to_vec();
        let jumps = finditer(&re(&format!(r"\bgoto\s+{}\s*;", esc(&text))), region, 0, region.len());
        let before = &clean[opening..at];
        let prior = re(&format!(r"({IDENT})\s*=(?!=)[^;{{}}]*;\s*\}}?\s*$")).search(before, 0);
        let Some(prior) = prior else { continue };
        let var = group(before, &prior, 1).to_vec();
        let words: Vec<Text> = re(IDENT).find_all(&expr).iter().map(|m| expr[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if jumps.is_empty() || !words.contains(&var) {
            continue;
        }
        let Some((ctype, declaration_end, _)) = declared_type(&clean[opening..], &var) else { continue };
        let fresh = cat(&[&var, &cs("_b")]);
        if clean.windows(fresh.len()).any(|w| w == &fresh[..]) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let line = clean[..opening + prior[2].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let lead: Text = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let indent = if lead.is_empty() { cs("    ") } else { lead };
        let renamed = sub_word(&expr, &var, &fresh);
        edits.push((at, opening + label[1].unwrap(), cat(&[&indent, &cs("return "), &renamed, &cs(";")])));
        let assign_start = opening + prior[2].unwrap();
        edits.push((assign_start, assign_start + var.len(), fresh.clone()));
        for jump in &jumps {
            edits.push((opening + jump[0].unwrap(), opening + jump[1].unwrap(), cat(&[&cs("return "), &expr, &cs(";")])));
        }
        let mut edited = splice(source, &edits);
        let line_end = opening + declaration_end;
        edited = cat(&[&edited[..line_end.min(edited.len())], &cs("\n    "), &ctype, &cs(" "), &var, &cs("_b;"), &edited[line_end.min(edited.len())..]]);
        out.push(("shared_return_split", edited));
    }
    Ok(out)
}

/// `re.sub(rf'(?<![\w.>]){var}\b', replacement, text)`.
fn sub_word(text: &[char], var: &[char], replacement: &[char]) -> Text {
    super::csource::sub_with(&re(&format!(r"(?<![\w.>]){}\b", esc(var))), text, |_, _| replacement.to_vec())
}

fn label_run_copy(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(span) = span_of(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let end = span.1;
    let Some(opening) = opening_of(&clean, span) else { return Ok(vec![]) };
    let region = &clean[opening..end];
    let labels = finditer(&re(&format!(r"(?<![\w.>:?])({IDENT})\s*:(?!:)")), region, 0, region.len());
    let mut out: Out = vec![];
    if labels.len() < 2 {
        return Ok(out);
    }
    for number in 0..labels.len() - 1 {
        let label = &labels[number];
        let name_ = group(region, label, 1).to_vec();
        if name_ == cs("default") || name_ == cs("else") {
            continue;
        }
        let run_start = opening + label[1].unwrap();
        let following = &labels[number + 1];
        let fstart = opening + following[0].unwrap();
        let run_full = &source[run_start..fstart];
        let (mut a, mut b) = (0, run_full.len());
        while a < b && run_full[a] == '\n' {
            a += 1;
        }
        while b > a && run_full[b - 1] == '\n' {
            b -= 1;
        }
        let run = &run_full[a..b];
        let run_clean = &clean[run_start..fstart];
        if strip(run).is_empty() || run.len() > 400 || re(r"\b(?:return|goto|for|while|do|switch|if|case)\b|[{}]").search(run_clean, 0).is_some() {
            continue;
        }
        let jumps: Vec<Vec<Option<usize>>> = finditer(&re(&format!(r"\bgoto\s+{}\s*;", esc(&name_))), region, 0, region.len())
            .into_iter()
            .filter(|m| {
                let s = opening + m[0].unwrap();
                (s as isize) < run_start as isize - name_.len() as isize - 1 || s > fstart
            })
            .collect();
        if jumps.is_empty() {
            continue;
        }
        let mut text = source.to_vec();
        for jump in jumps.iter().rev() {
            let js = opening + jump[0].unwrap();
            let je = opening + jump[1].unwrap();
            let indent = re(r"[ \t]*$").search(&source[..js], 0).map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
            let lines: Vec<Text> = run
                .split(|&c| c == '\n')
                .map(|l| if strip(l).is_empty() { l.to_vec() } else { cat(&[&indent, strip(l)]) })
                .collect();
            let body = lines.join(&'\n');
            let body = super::pattern_repairs::lstrip(&body).to_vec();
            text = cat(&[&text[..js], &body, &cs("\n"), &indent, &cs("goto "), group(region, following, 1), &cs(";"), &text[je..]]);
        }
        out.push(("label_run_copy", text));
    }
    Ok(out)
}

fn word_before(a: &[char]) -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>]){}\b", esc(a)))
}

fn dead_local_reuse(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let Some(span) = span_of(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let end = span.1;
    let Some(opening) = opening_of(&clean, span) else { return Ok(vec![]) };
    let Some(last) = clean[opening..end].iter().rposition(|&c| c == '}').map(|p| p + opening) else { return Err(Bail) };
    let body = &clean[opening..last];
    let names_re = re_m(&format!(r"^[ \t]*((?:u|s)(?:8|16|32)|int|unsigned)\s+({IDENT})\s*;"));
    let found = names_re.find_all(body);
    let names: Vec<Text> = found.iter().map(|m| group(body, m, 2).to_vec()).collect();
    let mut types: Vec<(Text, Text)> = vec![];
    for m in &found {
        let (t, n) = (group(body, m, 1).to_vec(), group(body, m, 2).to_vec());
        match types.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = t,
            None => types.push((n, t)),
        }
    }
    let mut result: Vec<Text> = vec![];
    let mut depth = 0i64;
    let elseb = re(r"\s*else\b");
    let leaves = re(r"(?:return[^;]*|goto\s+\w+)\s*;\s*\}$");
    for hit in re(r"[{}]|(?<![\w.])if\s*\(").find_all(body) {
        let h = &body[hit[0].unwrap()..hit[1].unwrap()];
        if h == ['{'] {
            depth += 1;
        } else if h == ['}'] {
            depth -= 1;
        } else if depth == 1 {
            let at = opening + hit[0].unwrap();
            let Some(paren) = clean.iter().skip(at).position(|&c| c == '(').map(|p| p + at) else { return Err(Bail) };
            let Some(after) = close_paren(&clean, paren) else { continue };
            let Some(brace) = clean.iter().skip(after).position(|&c| c == '{').map(|p| p + after) else { continue };
            if !strip(&clean[after..brace]).is_empty() {
                continue;
            }
            let Some(arm_end) = close(&clean, brace, '{', '}') else { continue };
            if elseb.match_at(&clean[arm_end..last.max(arm_end)], 0).is_some() || leaves.search(&clean[brace..arm_end], 0).is_none() {
                continue;
            }
            // inside a loop, the names swapped below the arm carry their old values round to the code above it
            let again = super::pure_value_chain_inline::repeated(&clean, opening, last);
            if again.iter().any(|&(from, to)| from < arm_end && arm_end < to) {
                continue;
            }
            let condition = &clean[paren..after];
            let rest = &clean[arm_end..last.max(arm_end)];
            for a in &names {
                let wa = word_before(a);
                if wa.search(condition, 0).is_none() {
                    continue;
                }
                let first_a = wa.search(rest, 0);
                let assign_a = re(&format!(r"{}\s*=(?!=)", esc(a)));
                if let Some(f) = &first_a {
                    if assign_a.match_at(&rest[f[0].unwrap()..], 0).is_none() {
                        continue;
                    }
                }
                for b in &names {
                    let wb = word_before(b);
                    if b == a || wb.search(&clean[at..arm_end], 0).is_some() {
                        continue;
                    }
                    let Some(first_b) = wb.search(rest, 0) else { continue };
                    if re(&format!(r"{}\s*=(?!=)", esc(b))).match_at(&rest[first_b[0].unwrap()..], 0).is_none() {
                        continue;
                    }
                    let fresh = cat(&[a, &cs("_b")]);
                    if clean.windows(fresh.len()).any(|w| w == &fresh[..]) {
                        continue;
                    }
                    let mut renamed = source[arm_end..last].to_vec();
                    if first_a.is_some() {
                        renamed = sub_word(&renamed, a, &fresh);
                    }
                    renamed = sub_word(&renamed, b, a);
                    let mut text = cat(&[&source[..arm_end], &renamed, &source[last..]]);
                    if first_a.is_some() {
                        let ty = types.iter().find(|e| e.0 == *a).map(|e| e.1.clone()).unwrap_or_else(|| cs("s32"));
                        let decl_re = re_m(&format!(r"^[ \t]*({})\s+{}\s*;[ \t]*\n", esc(&ty), esc(a)));
                        let Some(d) = decl_re.search(&text, 0) else { return Err(Bail) };
                        let whole = text[d[0].unwrap()..d[1].unwrap()].to_vec();
                        let pre = match whole.windows(a.len()).position(|w| w == &a[..]) {
                            Some(p) => whole[..p].to_vec(),
                            None => whole.clone(),
                        };
                        text = cat(&[&text[..d[1].unwrap()], &pre, &fresh, &cs(";\n"), &text[d[1].unwrap()..]]);
                    }
                    let drop = re_m(&format!(r"^[ \t]*(?:(?:u|s)(?:8|16|32)|int|unsigned)\s+{}\s*;[ \t]*\n", esc(b)));
                    if let Some(m) = drop.search(&text, 0) {
                        text = cat(&[&text[..m[0].unwrap()], &text[m[1].unwrap()..]]);
                    }
                    if text != source && !result.contains(&text) {
                        result.push(text);
                    }
                }
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result.into_iter().map(|t| ("dead_local_reuse", t)).collect())
}

fn is_decl_line(line: &[char]) -> bool {
    re(r"^[ \t]*(?:(?:u|s)(?:8|16|32|64)|f32|f64|char|short|int|long|unsigned|void)\b[^;(){}]*;[ \t]*$").match_at(line, 0).is_some()
}

fn byte_entry_copy(source: &[char], name: &[char]) -> Result<Option<Text>, Bail> {
    let Some(span) = span_of(source, name) else { return Ok(None) };
    let clean = blank(source);
    let (start, end) = span;
    let Some(opening) = opening_of(&clean, span) else { return Ok(None) };
    let header = &clean[start..opening];
    let params: Vec<Text> = re(&format!(r"\b(?:s32|u32|int|unsigned|long)\s+({IDENT})\s*[,)]")).find_all(header).iter().map(|m| group(header, m, 1).to_vec()).collect();
    let body = &clean[opening..end];
    for param in params {
        let p = esc(&param);
        let masks = finditer(&re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{p}\s*&\s*0[xX][fF][fF]\s*;")), body, 0, body.len());
        let uses = re(&format!(r"(?<![\w.>]){p}\b")).find_all(body).len();
        let fresh = cat(&[&param, &cs("_byte")]);
        if masks.len() < 2 || uses <= masks.len() || clean.windows(fresh.len()).any(|w| w == &fresh[..]) {
            continue;
        }
        let mut edited = source.to_vec();
        for hit in masks.iter().rev() {
            let (a, b) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
            edited = cat(&[&edited[..a], group(body, hit, 1), &cs(" = "), &fresh, &cs(" & 0xFF;"), &edited[b..]]);
        }
        let mut lines: Vec<Text> = edited[opening + 1..].split(|&c| c == '\n').map(|l| l.to_vec()).collect();
        let mut last = 0usize;
        for number in 1..lines.len() {
            let line = &lines[number];
            let decl = is_decl_line(line);
            if decl || strip(line).is_empty() {
                if decl {
                    last = number;
                }
                continue;
            }
            break;
        }
        let first = if lines.len() > 1 { lines[1].clone() } else { cs("    ") };
        let lead: Text = first.iter().take_while(|&&c| crate::scan::py_isspace(c)).copied().collect();
        let indent = if lead.is_empty() { cs("    ") } else { lead };
        lines.insert(last + 1, cat(&[&indent, &fresh, &cs(" = "), &param, &cs(";")]));
        lines.insert(1, cat(&[&indent, &cs("u8 "), &fresh, &cs(";")]));
        return Ok(Some(cat(&[&edited[..opening + 1], &lines.join(&'\n')])));
    }
    Ok(None)
}

type Pair = (usize, usize, Text, Text, Text, Text, Text, Text);

fn load_shift_pairs(source: &[char], name: &[char]) -> Vec<Pair> {
    let Some(span) = span_of(source, name) else { return vec![] };
    let clean = blank(source);
    let load = r"(?:M2C_FIELD\s*\(|\*\s*\(|\*\*|\*\s*[A-Za-z_])";
    let pair = re(&format!(r"({IDENT})\s*=\s*({load}[^;]*);\s*({IDENT})\s*=\s*({load}[^;]*?)\s*<<\s*(\d+)\s*;"));
    let tailer = re(r"[+-]\s*0[xX]?[0-9A-Fa-f]*\s*\)?$");
    let ws = re(r"\s+");
    let base = |t: &[char]| -> Text {
        let first = t.split(|&c| c == ',').next().unwrap_or(&[]);
        let x = sub(&tailer, first, &[]);
        sub(&ws, &x, &[])
    };
    let mut found = vec![];
    for hit in finditer(&pair, &clean, span.0, span.1) {
        let (b, l1, a, l0, s) = (group(&clean, &hit, 1), group(&clean, &hit, 2), group(&clean, &hit, 3), group(&clean, &hit, 4), group(&clean, &hit, 5));
        let both = cat(&[l1, &cs(" "), l0]);
        if a == b || re(&format!(r"(?<![\w.>])(?:{}|{})\b", esc(a), esc(b))).search(&both, 0).is_some() {
            continue;
        }
        if base(l1) != base(l0) {
            continue;
        }
        let sp = |k: usize| source[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let prefix = &source[..hit[0].unwrap()];
        let indent = re(r"[ \t]*$").search(prefix, 0).map(|m| prefix[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap_or_default();
        found.push((hit[0].unwrap(), hit[1].unwrap(), sp(3), sp(1), sp(4), sp(2), s.to_vec(), indent));
    }
    found
}

fn load_shift_split(source: &[char], name: &[char], only: Option<usize>) -> Option<Text> {
    let mut edits: Vec<Edit> = vec![];
    for (number, (a0, b0, a, b, l0, l1, shift, indent)) in load_shift_pairs(source, name).into_iter().enumerate() {
        if only.map_or(true, |o| o == number) {
            edits.push((a0, b0, cat(&[&a, &cs(" = "), &l0, &cs(";\n"), &indent, &b, &cs(" = "), &l1, &cs(";\n"), &indent, &a, &cs(" = "), &a, &cs(" << "), &shift, &cs(";")])));
        }
    }
    if edits.is_empty() { None } else { Some(splice(source, &edits)) }
}

fn load_shift_swap(source: &[char], name: &[char], only: usize) -> Option<Text> {
    let pairs = load_shift_pairs(source, name);
    if only >= pairs.len() {
        return None;
    }
    let (a0, b0, a, b, l0, l1, shift, indent) = pairs[only].clone();
    Some(splice(source, &[(a0, b0, cat(&[&a, &cs(" = "), &l0, &cs(" << "), &shift, &cs(";\n"), &indent, &b, &cs(" = "), &l1, &cs(";")]))]))
}

fn zero_arm_inversion(source: &[char], name: &[char]) -> Result<Option<Text>, Bail> {
    let Some(span) = span_of(source, name) else { return Ok(None) };
    let clean = blank(source);
    let end = span.1;
    let Some(opening) = opening_of(&clean, span) else { return Ok(None) };
    let region = &clean[opening..end];
    let mut depth = 0i64;
    for hit in re(r"[{}]|(?<![\w.])if\s*\(").find_all(region) {
        let h = &region[hit[0].unwrap()..hit[1].unwrap()];
        if h == ['{'] {
            depth += 1;
        } else if h == ['}'] {
            depth -= 1;
        } else if depth == 1 {
            let at = opening + hit[0].unwrap();
            let Some(paren) = clean.iter().skip(at).position(|&c| c == '(').map(|p| p + at) else { return Err(Bail) };
            let Some(after) = close_paren(&clean, paren) else { continue };
            let Some(arm) = re(r"\s*\{\s*return\s+0\s*;\s*\}").match_at(&clean[after..end], 0) else { continue };
            let rest_start = after + arm[1].unwrap();
            let Some(last) = clean[opening..end].iter().rposition(|&c| c == '}').map(|p| p + opening) else { return Err(Bail) };
            if last <= rest_start {
                continue;
            }
            let rest = &clean[rest_start..last];
            if re(r"return\s+[^;]+;\s*$").search(rest, 0).is_none() || re(r"\bfor\b|\bwhile\b|\bdo\b|\bswitch\b").search(rest, 0).is_some() {
                continue;
            }
            let condition = &source[paren + 1..after - 1];
            let flipped = match negate(condition) {
                Some(f) if !f.is_empty() => f,
                _ => continue,
            };
            let mut body = &source[rest_start..last];
            while let Some(l) = body.last() {
                if *l == '\n' { body = &body[..body.len() - 1] } else { break }
            }
            let _ = rstrip;
            return Ok(Some(cat(&[&source[..at], &cs("if ("), &flipped, &cs(") {"), body, &cs("\n    }\n    return 0;\n"), &source[last..]])));
        }
    }
    Ok(None)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Out, Bail> {
    let mut result: Out = vec![];
    let mut add = |family: &'static str, text: Option<Text>, result: &mut Out| {
        if let Some(t) = text {
            if !t.is_empty() && t != source && !result.iter().any(|(_, o)| *o == t) {
                result.push((family, t));
            }
        }
    };
    add("bank_index_first", bank_index_first(source, name, true), &mut result);
    add("bank_index_first", bank_index_first(source, name, false), &mut result);
    for (_, t) in bank_arm_scope(source, name) {
        add("bank_arm_scope", Some(t), &mut result);
    }
    for (_, t) in table_arm_scope(source, name) {
        add("table_arm_scope", Some(t), &mut result);
    }
    for (_, t) in shared_return_split(source, name)? {
        add("shared_return_split", Some(t), &mut result);
    }
    for (_, t) in label_run_copy(source, name)? {
        add("label_run_copy", Some(t), &mut result);
    }
    for (_, t) in dead_local_reuse(source, name)? {
        add("dead_local_reuse", Some(t), &mut result);
    }
    add("byte_entry_copy", byte_entry_copy(source, name)?, &mut result);
    add("load_shift_split", load_shift_split(source, name, None), &mut result);
    for number in 0..load_shift_pairs(source, name).len().min(6) {
        add("load_shift_split", load_shift_split(source, name, Some(number)), &mut result);
        add("load_shift_split", load_shift_swap(source, name, number), &mut result);
    }
    add("zero_arm_inversion", zero_arm_inversion(source, name)?, &mut result);
    let mut text = source.to_vec();
    if let Some(t) = bank_index_first(&text, name, true) {
        text = t;
    }
    if let Some(t) = byte_entry_copy(&text, name)? {
        text = t;
    }
    if let Some((_, t)) = dead_local_reuse(&text, name)?.into_iter().next() {
        text = t;
    }
    if let Some(t) = zero_arm_inversion(&text, name)? {
        text = t;
    }
    add("tile_arm_chains", Some(text), &mut result);
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{boolean, list, opt, s, text};
    let wrap = |r: Result<Out, Bail>| match r {
        Ok(r) => encode(&r),
        Err(_) => "ni".to_string(),
    };
    let strs = |r: Out| list(&r, |(_, t)| s(t));
    let ostr = |r: Result<Option<Text>, Bail>| match r {
        Ok(r) => opt(r, |t| s(&t)),
        Err(_) => "ni".to_string(),
    };
    let lst = |r: Result<Out, Bail>| match r {
        Ok(r) => strs(r),
        Err(_) => "ni".to_string(),
    };
    Some(match name {
        "tile_arm_chains.variants" => wrap(variants(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.bank_index_first" => opt(bank_index_first(&text(a[0]), &text(a[1]), boolean(a[2])), |t| s(&t)),
        "tile_arm_chains.bank_arm_scope" => strs(bank_arm_scope(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.table_arm_scope" => strs(table_arm_scope(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.shared_return_split" => lst(shared_return_split(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.label_run_copy" => lst(label_run_copy(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.dead_local_reuse" => lst(dead_local_reuse(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.byte_entry_copy" => ostr(byte_entry_copy(&text(a[0]), &text(a[1]))),
        "tile_arm_chains.load_shift_split" => opt(load_shift_split(&text(a[0]), &text(a[1]), None), |t| s(&t)),
        "tile_arm_chains.zero_arm_inversion" => ostr(zero_arm_inversion(&text(a[0]), &text(a[1]))),
        _ => "ni".to_string(),
    })
}
