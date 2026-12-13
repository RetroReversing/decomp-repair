//! guarded_loop_repairs.py: `sources` (a corrected bounds exit for old MIPS GCC) and `hints` (what to tell the agent about
//! a loop backedge). `probes` takes the app's project/function dictionaries and stays Python (its dispatch arm answers `ni`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from};
use super::{cs, escape};

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `sources(source, name, header='')`: the candidate bodies, in `dict.fromkeys` order.
pub fn sources(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some(mut part) = view(source, name) else { return vec![] };
    if source.len() > 128000 || re_m(r"\b(?:volatile|asm|__asm__)\b|^\s*#").search(source, 0).is_some() {
        return vec![];
    }
    part.end = rstrip(slice(&part.clean, 0, part.end)).len();
    let condition = format!(
        r"\(\s*\{{\s*(int|s32)\s+({IDENT})\s*=\s*({IDENT})\s*<\s*({IDENT})\s*;\s*\2\s*;\s*\}}\s*\)"
    );
    let matches = re(&format!(r"\bwhile\s*\(\s*{condition}\s*\)\s*\{{")).find_all(part.body());
    if matches.len() != 1 {
        return vec![];
    }
    let hit = &matches[0];
    let body0 = part.body();
    let start = part.opening + 1 + hit[0].unwrap();
    let opening = part.opening + hit[1].unwrap();
    let ty = group(body0, hit, 1).to_vec();
    let temp = group(body0, hit, 2).to_vec();
    let left = group(body0, hit, 3).to_vec();
    let bound = group(body0, hit, 4).to_vec();
    let Some(end) = close(&part.clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let tail = re(&format!(r"\s*return\s+{}\s*;\s*\Z", st(&escape(&bound))));
    if tail.match_at(slice(&part.clean, end, part.end.saturating_sub(1)), 0).is_none() {
        return vec![];
    }
    if left == bound || left == temp || bound == temp {
        return vec![];
    }
    let clean = &part.clean;
    let definition = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", st(&escape(name)))).search(slice(clean, 0, part.opening), 0);
    let Some(definition) = definition else { return vec![] };
    let signature = slice(clean, definition[0].unwrap(), definition[1].unwrap());
    for n in [&left, &bound] {
        if re(&format!(r"\bchar\s*\*\s*{}\s*[,)]", st(&escape(n)))).search(signature, 0).is_none() {
            return vec![];
        }
    }
    let body = slice(clean, opening + 1, end - 1);
    let (l, b, t, ty_s) = (st(&left), st(&bound), st(&temp), st(&ty));
    if re(&format!(r"\b{b}\s*(?:=(?!=)|[+\-*/&|^]=|\+\+|--)|(?&)\s*{b}\b")).search(body, 0).is_some() {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{l}|{b}|{t}|{ty_s}|while|if|return|break|goto)\b")).search(&both, 0).is_some() {
        return vec![];
    }
    if re(&format!(r"typedef[^;]*\bvolatile\b[^;]*\b{}\s*;", st(&escape(&ty)))).search(header, 0).is_some() {
        return vec![];
    }
    let label = re(&format!(r"\s*({IDENT})\s*:")).match_at(body, 0);
    let mut corrected = source.to_vec();
    if let Some(label) = label {
        let name_l = group(body, &label, 1).to_vec();
        for m in finditer(&re(&format!(r"\bgoto\s+({IDENT})\s*;")), body, 0, body.len()) {
            if group(body, &m, 1) != &name_l[..] {
                return vec![];
            }
        }
        let jumps = re(&format!(r"\bgoto\s+{}\s*;", st(&escape(&name_l)))).find_all(body);
        if !jumps.is_empty() {
            if jumps.len() != 1 {
                return vec![];
            }
            let jump = opening + 1 + jumps[0][0].unwrap();
            let jump_len = jumps[0][1].unwrap() - jumps[0][0].unwrap();
            let mut owners: Vec<(usize, Text)> = vec![];
            let region = slice(clean, opening + 1, jump);
            for control in re(r"\b(while|for|switch)\s*\(").find_all(region) {
                let at = opening + 1 + control[1].unwrap() - 1;
                let stop = close_paren(clean, at);
                let brace = match stop {
                    Some(s) if s != 0 => re(r"\s*\{").match_at(slice_from(clean, s), 0).map(|m| (s, m)),
                    _ => None,
                };
                if let Some((s, brace)) = brace {
                    let begin = s + brace[1].unwrap() - 1;
                    if let Some(finish) = close(clean, begin, '{', '}').filter(|&f| f != 0) {
                        if begin < jump && jump < finish {
                            owners.push((begin, group(region, &control, 1).to_vec()));
                        }
                    }
                }
            }
            let Some(top) = owners.iter().max() else { return vec![] };
            if top.1 != cs("while") || re(r"\b(?:do|for|switch)\b").search(slice(clean, top.0, jump), 0).is_some() {
                return vec![];
            }
            let prefix = slice(clean, opening + 1, jump);
            let guard = format!(r"if\s*\(\s*!\s*\(\s*{}\s*<\s*{}\s*\)\s*\)\s*$", st(&escape(&left)), st(&escape(&bound)));
            if re(&guard).search(prefix, 0).is_none() {
                return vec![];
            }
            corrected = edit(source, &[(jump, jump + jump_len, cs("break;"))]);
        }
    }
    let guard = cs(&format!("while (({{ {ty_s} {t}={l}<{b}; if (!{t}) return {b}; {t}; }})) "));
    let mut guarded = corrected[..start.min(corrected.len())].to_vec();
    guarded.extend(guard);
    guarded.extend_from_slice(slice_from(&corrected, opening));
    let mut out: Vec<Text> = vec![];
    for s in [guarded, corrected] {
        if s != source && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

const MSG1: &str = "A bounds-failure goto targets the outer loop body and can bypass its condition. Check the target backedge before trusting the lower diff score; keep a corrected exit as a separate hypothesis.";
const MSG2: &str = "Loop backedge destination and delay-slot comparison differ: check whether the branch returns to the bounds test or skips into its body. Retain a corrected inner-loop exit even if its isolated diff score is worse.";
const MSG3: &str = "Ordinary versus branch-likely mismatch: the delay slot is annulled on one path. Inspect its liveness and the loop condition/body destinations; try an explicit outer return guard with a function-only jump-threading profile. Opcode similarity is not a verdict.";

/// `hints(source, name, rows=None)`: `rows` are `(mark, left, right)` triples; a row of another length is `None` here
/// and skipped as the Python skips it.
pub fn hints(source: &[char], name: &[char], rows: &[Vec<Text>]) -> Vec<String> {
    let mut result = vec![];
    if !sources(source, name, &[]).is_empty() && re(r"\bgoto\b").search(source, 0).is_some() {
        result.push(MSG1.to_string());
    }
    let branch = re(r"\b(beqz|bnez|beq|bne)\s+(.+?),\s*(0x[0-9a-fA-F]+)\s*$");
    let ordinary = |s: &[char]| re(r"\bbeqz?\b").search(s, 0).is_some();
    let likely = |s: &[char]| re(r"\bbeq(?:z)?l\b").search(s, 0).is_some();
    for (index, row) in rows.iter().enumerate() {
        if row.len() != 3 {
            continue;
        }
        let (a, b) = (&row[1], &row[2]);
        let (left, right) = (branch.search(a, 0), branch.search(b, 0));
        let following = rows.get(index + 1);
        if let (Some(l), Some(r), Some(f)) = (&left, &right, following) {
            if group(a, l, 1) == group(b, r, 1)
                && group(a, l, 2) == group(b, r, 2)
                && group(a, l, 3) != group(b, r, 3)
                && f.len() == 3
                && crate::modules::pattern_repairs::contains(&f[1], "sltu")
                && re(r"\bnop\b").search(&f[2], 0).is_some()
            {
                result.push(MSG2.to_string());
            }
        }
        if (ordinary(a) && likely(b)) || (likely(a) && ordinary(b)) {
            result.push(MSG3.to_string());
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_loop_repairs.sources" => {
            let r = sources(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |t| s(t)))
        }
        "guarded_loop_repairs.hints" => {
            let rows: Vec<Vec<Text>> = if a[2] == "none" { vec![] } else { items(a[2]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect() };
            Some(list(&hints(&text(a[0]), &text(a[1]), &rows), |m| s(&cs(m))))
        }
        "guarded_loop_repairs.probes" => Some("ni".to_string()),
        _ => None,
    }
}
