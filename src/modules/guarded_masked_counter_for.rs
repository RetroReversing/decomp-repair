//! guarded_masked_counter_for.py: m2c's rotated loop over a narrow counter that starts at an expression, written as the
//! `for` loop it came from.
use super::csource::{blank, find, strip, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn flat(e: &[char]) -> Text {
    sub(&re(r"[\s()]"), e, &[])
}

fn count(text: &[char], name: &[char]) -> usize {
    let b = blank(text);
    re(&format!(r"\b{}\b", st(name))).find_all(&b).len()
}

fn after_close(clean: &[char], end: usize) -> usize {
    if clean[end - 1] == '}' { end } else { end + 1 }
}

fn find_ch(t: &[char], ch: char, from: usize) -> Option<usize> {
    (from..t.len()).find(|&i| t[i] == ch)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let head_rx = re_m(&format!(
        r"^([ \t]*)({ID}) = ([^;{{}}\n]+);\n[ \t]*({ID}) = \2 & (0[xX][0-9A-Fa-f]+|\d+);\n[ \t]*if \(([^{{}};\n]+)\) \{{\n[ \t]*do \{{\n"
    ));
    let mut out = vec![];
    for head in finditer(&head_rx, &clean, sp.0, sp.1) {
        out.extend(do_loop(source, &clean, sp, &head));
    }
    out.truncate(4);
    out
}

fn do_loop(source: &[char], clean: &[char], sp: (usize, usize), head: &[Option<usize>]) -> Vec<(Text, Text)> {
    let (indent, wide, start_g, narrow, mask, test_g) = (group(clean, head, 1), group(clean, head, 2), span(head, 3), group(clean, head, 4), group(clean, head, 5), span(head, 6));
    let mask_l: String = st(mask).to_lowercase();
    let kind = match mask_l.as_str() {
        "0xffff" | "65535" => "u16",
        "0xff" | "255" => "u8",
        _ => return vec![],
    };
    if wide == narrow {
        return vec![];
    }
    let (w, n) = (st(wide), st(narrow));
    let _ = test_g;
    let Some(outer) = find_ch(clean, '{', test_g_start(head)) else { return vec![] };
    let outer_end = close(clean, outer, '{', '}');
    let Some(inner) = find_ch(clean, '{', outer + 1) else { return vec![] };
    let inner_end = close(clean, inner, '{', '}');
    let (Some(outer_end), Some(inner_end)) = (outer_end, inner_end) else { return vec![] };
    if outer_end == 0 || inner_end == 0 {
        return vec![];
    }
    let tail_rx = re(&format!(r"[ \t]*while \({n} < ([^;{{}}\n]+)\);\n[ \t]*\}}[ \t]*\n"));
    let Some(tail) = tail_rx.match_at(clean, after_close(clean, inner_end)) else { return vec![] };
    let tail_end = tail[1].unwrap();
    if tail_end < outer_end {
        return vec![];
    }
    let test_text = strip(slice(source, test_g_start(head), head[13].unwrap())).to_vec();
    let Some(test) = re(&format!(r"{n} < (.+)\Z")).match_at(&test_text, 0) else { return vec![] };
    let guard0 = group(&test_text, &test, 1).to_vec();
    let bound = strip(slice(source, tail[2].unwrap(), tail[3].unwrap())).to_vec();
    let start = strip(slice(source, start_g.0, start_g.1)).to_vec();
    // the local that holds the start value, set just above the counter
    let mut local: Option<(usize, Text, Text)> = None;
    {
        let before_rx = re_m(&format!(r"^[ \t]*({ID}) = ([^;{{}}\n]+);\n\Z"));
        let trunc = &clean[..head[0].unwrap()];
        if let Some(b) = before_rx.search(trunc, sp.0) {
            let v = group(trunc, &b, 1).to_vec();
            if v == start && start != wide {
                local = Some((b[0].unwrap(), v, strip(slice(source, b[4].unwrap(), b[5].unwrap())).to_vec()));
            }
        }
    }
    let mut guard = guard0;
    if let Some((_, v, val)) = &local {
        let mut repl = cs("(");
        repl.extend(val);
        repl.push(')');
        guard = sub(&re(&format!(r"\b{}\b", st(v))), &guard, &repl);
    }
    if flat(&guard) != flat(&bound) || count(&bound, wide) != 0 || count(&bound, narrow) != 0 {
        return vec![];
    }
    let body_start = find_ch(clean, '\n', inner).map_or(0, |i| i + 1);
    let lim = inner_end - 1;
    let body_end = if body_start <= lim { (body_start..lim).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1) } else { 0 };
    let mut body: Text = if body_end > body_start { source[body_start..body_end].to_vec() } else { vec![] };
    let last = re_m(&format!(r"^[ \t]*{n} = {w} & {};\n\Z", st(mask))).search(&body, 0);
    let step = re_m(&format!(r"^[ \t]*(?:{w} \+= 1|{w}\+\+|\+\+{w});\n")).search(&body, 0);
    let (Some(last), Some(step)) = (last, step) else { return vec![] };
    if step[0].unwrap() > last[0].unwrap() {
        return vec![];
    }
    let rest: Text = if step[1].unwrap() < last[0].unwrap() { body[step[1].unwrap()..last[0].unwrap()].to_vec() } else { vec![] };
    if count(&rest, wide) != 0 || count(&rest, narrow) != 0 || re(r"\b(?:continue|goto)\b").search(&blank(&body), 0).is_some() {
        return vec![];
    }
    body = [&body[..step[0].unwrap()], &rest[..]].concat();
    let mask_p = format!(r"\b{w}\s*&\s*{}\b", st(mask));
    body = sub(&re(&format!(r"\({mask_p}\)")), &body, narrow);
    body = sub(&re(&mask_p), &body, narrow);
    let mut renamed: Vec<Text> = vec![];
    let counter_write = |x: &str| format!(r"\b{x}\s*(?:[-+*/&|^]?=(?!=)|\+\+|--)|(?:\+\+|--|(?&))\s*{x}\b");
    let copies: Vec<Text> = re_m(&format!(r"^[ \t]*({ID}) = {n};\n")).find_all(&body).iter().map(|m| group(&body, m, 1).to_vec()).collect();
    for copy in copies {
        let c = st(&copy);
        let line = re_m(&format!(r"^[ \t]*{c} = {n};\n"));
        if copy != narrow
            && count(slice(source, sp.0, sp.1), &copy) == count(&body, &copy) + 1
            && re(&counter_write(&c)).find_all(&blank(&body)).len() == 1
        {
            let removed = sub(&line, &body, &[]);
            body = sub(&re(&format!(r"\b{c}\b")), &removed, narrow);
            renamed.push(copy);
        }
    }
    if count(&body, wide) != 0 || re(&counter_write(&n)).search(&body, 0).is_some() {
        return vec![];
    }
    if count(slice(source, tail_end, sp.1), wide) != 0 {
        return vec![];
    }
    // dedent
    let prefix = {
        let mut p = indent.to_vec();
        p.extend(cs("        "));
        p
    };
    let body: Text = body.split(|&c| c == '\n').map(|l| if l.starts_with(&prefix) { l[4..].to_vec() } else { l.to_vec() }).collect::<Vec<_>>().join(&'\n');

    let build = |first: &[char], drop_local: bool| -> Option<Text> {
        let begin = if drop_local { local.as_ref().unwrap().0 } else { head[0].unwrap() };
        let mut lp = indent.to_vec();
        lp.extend(cs(&format!("for ({n} = ")));
        lp.extend(first);
        lp.extend(cs(&format!("; {n} < ")));
        lp.extend(&bound);
        lp.extend(cs(&format!("; {n}++) {{\n")));
        lp.extend(&body);
        lp.extend(indent);
        lp.extend(cs("}\n"));
        let mut text = source[..begin].to_vec();
        text.extend(lp);
        text.extend(&source[tail_end..]);
        let end = sp.1 + text.len() - source.len();
        let mut function = text[sp.0..end].to_vec();
        let decl = re_m(&format!(r"^([ \t]*)(?:s32|u32|int|s16|u16|u8|M2C_UNK)[ \t]+{n};"));
        let m = decl.search(&function, 0)?;
        let mut repl = group(&function, &m, 1).to_vec();
        repl.extend(cs(&format!("{kind} {n};")));
        function = [&function[..m[0].unwrap()], &repl[..], &function[m[1].unwrap()..]].concat();
        let mut dead_list: Vec<Text> = vec![wide.to_vec()];
        dead_list.extend(renamed.iter().cloned());
        if drop_local {
            dead_list.push(local.as_ref().unwrap().1.clone());
        }
        for dead in dead_list {
            if count(&function, &dead) == 1 {
                let d = st(&escape(&dead));
                if let Some(m) = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{d};\n")).search(&function, 0) {
                    function = [&function[..m[0].unwrap()], &function[m[1].unwrap()..]].concat();
                }
            }
        }
        let mut res = text[..sp.0].to_vec();
        res.extend(function);
        res.extend(&text[end..]);
        Some(res)
    };
    let mut children: Vec<Option<Text>> = vec![];
    if let Some((_, v, val)) = &local {
        let uses = count(slice(source, sp.0, sp.1), v);
        if uses <= 4 && count(&bound, v) == 0 && count(&body, v) == 0 {
            children.push(build(val, true));
        }
    }
    children.push(build(&start, false));
    let _ = rstrip;
    children.into_iter().flatten().map(|c| (cs("guarded_masked_counter_for"), c)).collect()
}

fn test_g_start(head: &[Option<usize>]) -> usize {
    head[12].unwrap()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_masked_counter_for.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
