//! compared_load_inline_repairs.py: a load m2c held in a temporary that only comparisons read, written into each
//! comparison instead. Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, splice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;
const FAMILY: &str = "compared_load_inline";
const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 24;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn operand() -> String {
    format!(r"(?:M2C_FIELD\s*\([^;]*?\)|{IDENT}(?:\s*->\s*{IDENT})*)")
}

fn flip_of(op: &str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

fn find_ch(t: &[char], c: char) -> Option<usize> {
    t.iter().position(|&x| x == c)
}

fn load(text: &[char]) -> Option<Text> {
    let text = strip(text);
    if rx(&[&cs(r"(?:M2C_FIELD\s*\(.*\))\Z")], DOTALL).match_at(text, 0).is_some() {
        let at = find_ch(text, '(').map_or(-1isize, |p| p as isize);
        // `close(text, -1)` would read from the end: Python never gets there, `M2C_FIELD` always has its `(`
        if at < 0 || close_paren(text, at as usize) != Some(text.len()) {
            return None;
        }
        let calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(text);
        let ok = calls.iter().all(|c| group(text, c, 1) == cs("M2C_FIELD").as_slice());
        return ok.then(|| text.to_vec());
    }
    if re(&format!(r"(?:{IDENT}(?:\s*->\s*{IDENT})+)\Z")).match_at(text, 0).is_some() {
        return Some(text.to_vec());
    }
    None
}

fn stored_value(body: &[char], use_: (usize, usize)) -> bool {
    let line = (super::csource::rfind_char(body, '\n', use_.0) + 1) as usize;
    let head = &body[line..use_.0];
    re(r"(?:[ \t]*[^;={}\n(][^;={}\n]*?\s*=\s*)\Z").match_at(head, 0).is_some()
        && re(r"[<>!=+*/%&|^-]\s*=\s*$").search(head, 0).is_none()
        && re(r"\s*;").match_at(slice(body, use_.1, body.len()), 0).is_some()
}

#[derive(Clone)]
struct Site {
    side: u8, // 0 left, 1 right, 2 value
    use_: (usize, usize),
    op_end: usize,
    op: String,
}

struct Plan {
    assign: (usize, usize, usize, usize), // start, end, rhs start, rhs end
    sites: Vec<Site>,
    load: Text,
    declared: Option<(usize, usize)>,
}

fn flip_sets(plans: &[Plan]) -> Vec<Vec<usize>> {
    let live: Vec<usize> = plans.iter().enumerate().filter(|(_, p)| p.sites.iter().any(|s| s.side == 0)).map(|(i, _)| i).collect();
    let mut sets: Vec<Vec<usize>> = vec![vec![], live.clone()];
    sets.extend(live.iter().map(|&i| vec![i]));
    for n in 2..live.len() {
        sets.push(live[..n].to_vec());
        sets.push(live[live.len() - n..].to_vec());
    }
    let mut out: Vec<Vec<usize>> = vec![];
    for s in sets {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let body = &clean[opening..end];
    let assign_re = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<var>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;]+);[ \t]*\n"));
    let (g_var, g_rhs) = (assign_re.names["var"], assign_re.names["rhs"]);
    let store_re = re_m(r"^[ \t]*(?P<lhs>[^;={}\n]+?)\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    let g_lhs = store_re.names["lhs"];
    let mut plans: Vec<Plan> = vec![];
    for a in finditer(&assign_re, body, 0, body.len()) {
        let (astart, aend) = (a[0].unwrap(), a[1].unwrap());
        let var = st(group(body, &a, g_var));
        let Some(ld) = load(group(body, &a, g_rhs)) else { continue };
        let _ = ld;
        let mentions: Vec<(usize, usize)> =
            re(&format!(r"(?<![\w.>]){var}\b")).find_all(body).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        let uses: Vec<(usize, usize)> = mentions.iter().copied().filter(|m| m.0 >= aend).collect();
        let mut others: Vec<(usize, usize)> = mentions.iter().copied().filter(|m| m.0 < astart).collect();
        let before_assign = &body[..astart];
        let declared = re_m(&format!(r"^[ \t]*[\w ]+?\s+\**{var}\s*;")).search(before_assign, 0).map(|d| (d[0].unwrap(), d[1].unwrap()));
        if let Some(d) = declared {
            others.retain(|m| !(d.0 <= m.0 && m.0 < d.1));
        }
        if !others.is_empty() || uses.is_empty() {
            continue;
        }
        let mut sites: Option<Vec<Site>> = Some(vec![]);
        let after_re = re(r"\s*(<=|>=|==|!=|<|>)(?![<>=])\s*");
        let before_re = re(r"(<=|>=|==|!=|<|>)\s*$");
        for &u in &uses {
            let after = after_re.match_at(slice(body, u.1, body.len()), 0);
            let before = before_re.search(&body[..u.0], 0);
            let prefix = &body[..u.0];
            let trimmed = super::pattern_repairs::rstrip(prefix);
            let last_is_angle = matches!(trimmed.last(), Some('<') | Some('>'));
            let list = sites.as_mut().unwrap();
            if let (Some(af), false) = (&after, last_is_angle) {
                let op = st(slice(&body[u.1..], af[2].unwrap(), af[3].unwrap()));
                list.push(Site { side: 0, use_: u, op_end: af[1].unwrap(), op });
            } else if before.is_some() && re(r"\s*[<>=]").match_at(slice(body, u.1, body.len()), 0).is_none() {
                list.push(Site { side: 1, use_: u, op_end: 0, op: String::new() });
            } else if stored_value(body, u) {
                list.push(Site { side: 2, use_: u, op_end: 0, op: String::new() });
            } else {
                sites = None;
                break;
            }
        }
        let Some(sites) = sites else { continue };
        if sites.is_empty() || sites.iter().all(|s| s.side == 2) {
            continue;
        }
        let last_use = uses[uses.len() - 1];
        let mut last = last_use.0;
        if stored_value(body, last_use) {
            last = (super::csource::rfind_char(body, '\n', last) + 1) as usize;
        }
        let region = slice(body, aend, last);
        let skip = ["M2C_FIELD", "if", "while", "for", "switch", "return", "sizeof"];
        let calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(region).iter().any(|c| !skip.contains(&st(group(region, c, 1)).as_str()));
        let ident_full = re(&format!(r"(?:{IDENT})\Z"));
        let stores = finditer(&store_re, region, 0, region.len())
            .iter()
            .any(|m| ident_full.match_at(strip(group(region, m, g_lhs)), 0).is_none());
        if calls || stores {
            continue;
        }
        let (rs, re_) = (a[2 * g_rhs].unwrap(), a[2 * g_rhs + 1].unwrap());
        let source_load = strip(slice(source, opening + rs, opening + re_)).to_vec();
        plans.push(Plan { assign: (astart, aend, rs, re_), sites, load: source_load, declared });
    }
    if plans.is_empty() {
        return vec![];
    }
    let oper = rx(&[&cs(&operand())], 0);
    let mut result: Vec<(String, Text)> = vec![];
    for flipped in flip_sets(&plans) {
        let mut edits: Vec<Edit> = vec![];
        for (number, plan) in plans.iter().enumerate() {
            let flip = flipped.contains(&number);
            edits.push((opening + plan.assign.0, opening + plan.assign.1, vec![]));
            if let Some(d) = plan.declared {
                let nl = body[d.0..].iter().position(|&c| c == '\n').map_or(-1isize, |p| (d.0 + p) as isize);
                edits.push((opening + d.0, (opening as isize + nl + 1) as usize, vec![]));
            }
            for site in &plan.sites {
                let inline = (opening + site.use_.0, opening + site.use_.1, plan.load.clone());
                if !flip || site.side != 0 {
                    edits.push(inline);
                    continue;
                }
                let other_start = opening + site.use_.1 + site.op_end;
                let Some(o) = oper.match_at(slice(&clean, other_start, clean.len()), 0) else {
                    edits.push(inline);
                    continue;
                };
                let text_o = slice(&clean, other_start, other_start + o[1].unwrap());
                let m2c = text_o.starts_with(&cs("M2C_FIELD"));
                let paren = find_ch(text_o, '(').map_or(-1isize, |p| p as isize);
                let closed = if m2c { close_paren(&clean, (other_start as isize + paren) as usize) } else { None };
                if m2c && closed.is_none() {
                    edits.push(inline);
                    continue;
                }
                let other_end = if m2c { closed.unwrap() } else { other_start + o[1].unwrap() };
                let mut new = source[other_start..other_end].to_vec();
                new.extend(cs(&format!(" {} ", flip_of(&site.op))));
                new.extend_from_slice(&plan.load);
                edits.push((opening + site.use_.0, other_end, new));
            }
        }
        let mut uniq: Vec<Edit> = vec![];
        for e in edits {
            if !uniq.contains(&e) {
                uniq.push(e);
            }
        }
        uniq.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        let text = splice(source.to_vec(), &uniq);
        if text.as_slice() != source && !result.iter().any(|r| r.1 == text) {
            result.push((FAMILY.to_string(), text));
        }
    }
    let _ = escape;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compared_load_inline_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
