//! identical_statement_comove.py: the same one-line statement moved the same way in every run that has it. Complete.
use super::integer_repair_support::view;
use super::pattern_repairs::re;
use super::csource::sub;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "identical_statement_comove";
const LIMIT: usize = 96;
const PARTIAL_LIMIT: usize = 96;
const NEAREST: [i64; 6] = [-1, 1, -2, 2, -3, 3];
const OFFSETS: [i64; 6] = [-3, -2, -1, 1, 2, 3];

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

fn plain(line: &[char]) -> bool {
    let text = strip(line);
    if text.last() != Some(&';') {
        return false;
    }
    if ["if", "else", "while", "for", "switch", "return", "goto", "case", "default", "break", "continue", "#"].iter().any(|p| starts(text, p)) {
        return false;
    }
    if text.contains(&'{') || text.contains(&'}') || re(r"^(?:register\s+)?(?:u8|u16|u32|s8|s16|s32|f32|f64|unsigned|int|char|short|long|void|struct|const)\b").match_at(text, 0).is_some() {
        return false;
    }
    if re(r"(?<!\w):(?!:)").search(text, 0).is_some() || text.windows(8).any(|w| w == cs("volatile").as_slice()) {
        return false;
    }
    let stripped = sub(&re(r"\(\s*(?:u8|u16|u32|s8|s16|s32|f32|f64|int|unsigned|char|short|long)\s*\*?\s*\)"), text, &[]);
    re(r"\b[A-Za-z_]\w*\s*\(").search(&stripped, 0).is_none()
}

fn move_all(lines: &[Text], found: &[usize], offset: i64, low: usize, high: usize) -> Option<Vec<Text>> {
    let mut result = lines.to_vec();
    let mut order = found.to_vec();
    order.sort();
    if offset > 0 {
        order.reverse();
    }
    for index in order {
        let target = index as i64 + offset;
        if target < low as i64 || target >= high as i64 {
            return None;
        }
        let target = target as usize;
        for k in index.min(target)..=index.max(target) {
            if !plain(&result[k]) {
                return None;
            }
        }
        let line = result.remove(index);
        result.insert(target, line);
    }
    if result == lines { None } else { Some(result) }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let lines: Vec<Text> = source.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let count = |end: usize| source[..end.min(source.len())].iter().filter(|&&c| c == '\n').count();
    let begin = count(part.opening);
    let finish = count(part.end);
    let mut where_: Vec<(Text, Vec<usize>)> = vec![];
    for index in (begin + 1)..finish.min(lines.len()) {
        if plain(&lines[index]) {
            let key = strip(&lines[index]).to_vec();
            match where_.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => v.push(index),
                None => where_.push((key, vec![index])),
            }
        }
    }
    let shared: Vec<&Vec<usize>> = where_.iter().map(|(_, v)| v).filter(|v| (2..=8).contains(&v.len())).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let join = |m: &[Text]| -> Text { m.join(&'\n') };
    for found in &shared {
        for offset in OFFSETS {
            if let Some(moved) = move_all(&lines, found, offset, begin + 1, finish) {
                if !moved.is_empty() && out.len() < LIMIT {
                    out.push((cs(FAMILY), join(&moved)));
                }
            }
        }
    }
    let mut seen: Vec<Text> = out.iter().map(|(_, t)| t.clone()).collect();
    let mut partial = 0;
    for offset in NEAREST {
        for found in &shared {
            if found.len() < 3 {
                continue;
            }
            for skipped in 0..found.len() {
                let rest: Vec<usize> = found[..skipped].iter().chain(&found[skipped + 1..]).copied().collect();
                let text = move_all(&lines, &rest, offset, begin + 1, finish).map(|m| join(&m));
                if let Some(text) = text {
                    if !text.is_empty() && !seen.contains(&text) && partial < PARTIAL_LIMIT {
                        seen.push(text.clone());
                        out.push((cs(FAMILY), text));
                        partial += 1;
                    }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "identical_statement_comove.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
