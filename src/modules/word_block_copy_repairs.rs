//! word_block_copy_repairs.py: m2c's word-by-word copy of a small block, as the struct assignment it was.
use super::csource::{blank, find, rfind_char, sub};
use super::global_record_copy_repairs::int0;
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use super::{cs, escape};

const FAMILY: &str = "word_block_copy";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn field(g: &str) -> String {
    // a base is a pointer or a symbol's address (`&D_8010`)
    format!(r"M2C_FIELD\(\s*(?P<{g}>(?:(?&)\s*)?{IDENT})\s*,\s*s32\s*\*\s*,\s*(?P<{g}o>{NUM})\s*\)")
}

struct Store {
    start: usize,
    end: usize,
    indent: Vec<char>,
    d: Vec<char>,
    d_off: Vec<char>,
    s: Option<Vec<char>>,
    s_off: Option<Vec<char>>,
    t: Option<Vec<char>>,
}

struct Hoist {
    start: usize,
    end: usize,
    t: Vec<char>,
    s: Vec<char>,
    s_off: Vec<char>,
}

/// `variants(source, name)`. `None`: an offset Python's `int(text, 0)` rejects (`010`) or that does not fit.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    let store_re = re_m(&format!(
        r"^(?P<indent>[ \t]*){}\s*=\s*(?:\(\s*s32\s*\)\s*)?(?:{}|(?P<t>{IDENT}))\s*;[ \t]*\n",
        field("d"),
        field("s")
    ));
    let hoist_re = re_m(&format!(r"^[ \t]*(?P<t>{IDENT})\s*=\s*{}\s*;[ \t]*\n", field("s")));
    let sn = &store_re.names;
    let parse = |m: &[Option<usize>]| -> Store {
        let opt = |k: &str| if m[2 * sn[k]].is_some() { Some(group(&clean, m, sn[k]).to_vec()) } else { None };
        Store {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            indent: group(&clean, m, sn["indent"]).to_vec(),
            d: group(&clean, m, sn["d"]).to_vec(),
            d_off: group(&clean, m, sn["do"]).to_vec(),
            s: opt("s"),
            s_off: opt("so"),
            t: opt("t"),
        }
    };
    let mut result = vec![];
    let mut pos = opening + 1;
    loop {
        let text_end = &clean[..end.min(clean.len())];
        let Some(m) = (if pos <= text_end.len() { store_re.search(text_end, pos) } else { None }) else { break };
        let first = parse(&m);
        pos = first.end;
        let mut hoist: Option<Hoist> = None;
        let r = rfind_char(&clean, '\n', first.start - 1);
        let before = if r >= opening as isize { (r + 1) as usize } else { 0 };
        if let Some(h) = hoist_re.match_at(&clean, before) {
            if h[1].unwrap() == first.start {
                let hn = &hoist_re.names;
                hoist = Some(Hoist {
                    start: h[0].unwrap(),
                    end: h[1].unwrap(),
                    t: group(&clean, &h, hn["t"]).to_vec(),
                    s: group(&clean, &h, hn["s"]).to_vec(),
                    s_off: group(&clean, &h, hn["so"]).to_vec(),
                });
            }
        }
        let mut run: Vec<Store> = vec![first];
        let mut cursor = run[0].end;
        while let Some(m) = store_re.match_at(&clean, cursor) {
            let nxt = parse(&m);
            if nxt.indent != run[0].indent {
                break;
            }
            cursor = nxt.end;
            run.push(nxt);
        }
        // (store index, source name, source offset)
        let mut words: Vec<(usize, Vec<char>, i128)> = vec![];
        for (i, st) in run.iter().enumerate() {
            if let Some(t) = &st.t {
                match &hoist {
                    Some(h) if &h.t == t => words.push((i, h.s.clone(), int0(&h.s_off)?)),
                    _ => break,
                }
            } else {
                words.push((i, st.s.clone().unwrap(), int0(st.s_off.as_ref().unwrap())?));
            }
        }
        let mut prefix_len = 0;
        for (k, w) in words.iter().enumerate() {
            let st = &run[w.0];
            let bad = st.d != run[0].d
                || w.1 != words[0].1
                || int0(&st.d_off)? != int0(&run[0].d_off)? + 4 * k as i128
                || w.2 != words[0].2 + 4 * k as i128;
            if bad {
                break;
            }
            prefix_len += 1;
        }
        words.truncate(prefix_len);
        if words.len() < 2 || (hoist.is_some() && !words.iter().any(|w| run[w.0].t.is_some())) {
            continue;
        }
        let n = words.len();
        let dst: String = run[0].d.iter().collect();
        let src: String = words[0].1.iter().collect();
        let (dbase, sbase) = (int0(&run[0].d_off)?, words[0].2);
        // a block copied onto itself a few words along reads what it has just written; the assignment would not
        if dst == src && dbase != sbase && (dbase - sbase).abs() < 4 * n as i128 {
            continue;
        }
        let record = format!("__repair_words{n}");
        let typedef = format!("typedef struct {{ s32 w[{n}]; }} {record};\n");
        let start = hoist.as_ref().map_or(run[0].start, |h| h.start);
        let stop = run[words.last().unwrap().0].end;
        let line: Vec<char> = format!(
            "{}M2C_FIELD({dst}, {record} *, 0x{dbase:X}) = *({record} *) ((s8 *) {src} + 0x{sbase:X});\n",
            run[0].indent.iter().collect::<String>()
        )
        .chars()
        .collect();
        let mut text: Vec<char> = source[..start].to_vec();
        text.extend_from_slice(&line);
        text.extend_from_slice(slice_from(source, stop));
        if let Some(h) = &hoist {
            let k = words.iter().position(|w| run[w.0].t.is_some()).unwrap();
            let split = start + line.len();
            let rest = slice_from(&text, split).to_vec();
            let pat = re(&format!(r"\b{}\b", escape(&h.t).iter().collect::<String>()));
            let repl: Vec<char> = format!("M2C_FIELD({dst}, s32 *, 0x{:X})", dbase + 4 * k as i128).chars().collect();
            let rest = sub(&pat, &rest, &repl);
            text.truncate(split);
            text.extend(rest);
        }
        let at = (rfind_char(source, '\n', sp.0) + 1) as usize;
        let td: Vec<char> = typedef.chars().collect();
        let has = text.windows(td.len()).any(|w| w == &td[..]);
        let mut full = slice(&text, 0, at).to_vec();
        if !has {
            full.extend_from_slice(&td);
        }
        full.extend_from_slice(slice_from(&text, at));
        result.push((cs(FAMILY), full));
        if result.len() >= 3 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_block_copy_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn copies_from_a_symbols_address_are_one_assignment() {
        let source = "void f(void *p) {\n    M2C_FIELD(p, s32 *, 4) = (s32) M2C_FIELD(&D_table, s32 *, 0);\n    M2C_FIELD(p, s32 *, 8) = (s32) M2C_FIELD(&D_table, s32 *, 4);\n}\n";
        let all = children(source);
        assert!(all.iter().any(|c| c.contains("M2C_FIELD(p, __repair_words2 *, 0x4) = *(__repair_words2 *) ((s8 *) &D_table + 0x0);")), "{all:?}");
        // two symbols are two sources
        assert!(children(&source.replace("&D_table, s32 *, 4", "&D_other, s32 *, 4")).is_empty());
        // the second word is the one just stored
        assert!(children(&source.replace("(p, s32 *", "(&D_table, s32 *").replace("(&D_table, s32 *, 8)", "(&D_table, s32 *, 0x8)")).is_empty());
    }
}
