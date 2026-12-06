//! fenced_constant_web_donor: a constant call argument held by a fenced local (`do { t = 9; } while (0); f(p, t, t);`)
//! written in another function-wide scratch local instead, the fence hoisted to the head of its statement run, and one
//! assignment web of that scratch local split off, as one child.
//!
//! A 175-instruction N64 race-object setup switch (SN64 GCC 2.7.2 build 0001, -O1): the case-7 size
//! `v = d * 0x4B; temp_v0 = v; temp_v0 = v / 0x1000;` passed as `(s16) temp_v0` twice had its product and quotient in
//! `$v0` where the target has `$a2`, unless `temp_v0` was also live where `$v0` is busy elsewhere; the only such use was
//! a later case's `hpu & 3`, which then sat in `$a2` instead of the target's `$a0` (15). global.c gives a pseudo its
//! preferred hard register (`$v0`, tied through the product's last `subu`) unless that register is live somewhere in the
//! pseudo's life (a hard conflict). Giving the `& 3` web its own local and writing case 8's fenced constant 9 in
//! `temp_v0`, fenced *before* the case's `0x1F0` store through `$v0`, keeps the conflict and frees `$a0`: 15 -> 0. Each
//! half alone stays at 15 or 25, so they come as one child. The constant's register (`$a2`, the call's third
//! argument) is the one the donor already prefers, so the donated web costs nothing where the target has it.
//!
//! Faithful: the donor is assigned before it is read in the donated region and is not read there otherwise.
use super::csource::{blank, find};
use super::local_web_split::{apply, identifiers, plans_of, Plan};
use super::pattern_repairs::{finditer, re, re_m};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fenced_constant_web_donor",
    families: &["fenced_constant_web_donor"],
    needs: &["source", "name"],
    order: 1501,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fenced_constant_web_donor";
const LIMIT: usize = 24;
type Text = Vec<char>;

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every whole-word occurrence of `word` in `text[from..to]`.
fn words(text: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut found = vec![];
    let n = word.len();
    let mut i = from;
    while i + n <= to.min(text.len()) {
        if &text[i..i + n] == word
            && (i == 0 || !is_ident(text[i - 1]))
            && (i + n >= text.len() || !is_ident(text[i + n]))
            && !(i > 0 && (text[i - 1] == '.' || (i > 1 && text[i - 2] == '-' && text[i - 1] == '>')))
        {
            found.push(i);
            i += n;
        } else {
            i += 1;
        }
    }
    found
}

/// The innermost `{` before `at` that is still open there.
fn enclosing_open(clean: &[char], from: usize, at: usize) -> Option<usize> {
    let mut stack = vec![];
    for (i, &c) in clean.iter().enumerate().take(at).skip(from) {
        if c == '{' {
            stack.push(i);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack.pop()
}

fn matching_close(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip_space_back(clean: &[char], mut at: usize) -> usize {
    while at > 0 && clean[at - 1].is_whitespace() {
        at -= 1;
    }
    at
}

/// Where a statement that ends just before `end` (after its `;`) starts: just after the previous `;`, `{`, `}` or `:`,
/// with balanced parentheses in between; `None` for anything that is not a plain statement.
fn statement_start(clean: &[char], end: usize, floor: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = end;
    while i > floor {
        let c = clean[i - 1];
        match c {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' | ':' if depth == 0 => return Some(i),
            _ => {}
        }
        i -= 1;
    }
    None
}

/// The hoist places for a statement that starts at `start`: the place itself, then before each earlier plain statement
/// of the same run (stopping at a block opening, a label or a closing brace), never past one that names `avoid`.
fn hoist_places(clean: &[char], start: usize, floor: usize, avoid: &[&[char]]) -> Vec<usize> {
    let mut places = vec![start];
    let mut at = start;
    loop {
        let end = skip_space_back(clean, at);
        if end <= floor || clean[end - 1] != ';' {
            break;
        }
        let Some(begin) = statement_start(clean, end - 1, floor) else { break };
        let body: String = clean[begin..end].iter().collect();
        let head = body.trim_start();
        if head.starts_with("for") || head.starts_with("return") || head.starts_with("break") || head.starts_with("goto") {
            break;
        }
        if avoid.iter().any(|w| !words(clean, w, begin, end).is_empty()) {
            break;
        }
        places.push(begin);
        at = begin;
    }
    places
}

/// The statement before the block opened at `open`: an `if (...)`/`else` head; its start.
fn block_statement_start(clean: &[char], open: usize, floor: usize) -> Option<usize> {
    let before = skip_space_back(clean, open);
    if before == 0 || clean[before - 1] != ')' {
        return None;
    }
    // Find the matching '(' and the keyword before it.
    let mut depth = 0i64;
    let mut i = before;
    while i > floor {
        let c = clean[i - 1];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        i -= 1;
    }
    let paren = i - 1;
    let k = skip_space_back(clean, paren);
    if k >= 2 && &clean[k - 2..k] == t("if").as_slice() && (k == 2 || !is_ident(clean[k - 3])) {
        return Some(k - 2);
    }
    None
}

/// The donor is a plain integer scalar declared at the top of the function (a pointer or a float cannot hold the
/// constant faithfully).
fn integer_local(clean: &[char], opening: usize, end: usize, donor: &[char]) -> bool {
    let d: String = donor.iter().collect();
    let decl = re_m(&format!(r"^[ \t]*((?:unsigned|signed|register|[us](?:8|16|32)|char|short|int|long)(?:[ \t]+(?:unsigned|signed|char|short|int|long))*)[ \t]+{d}[ \t]*;"));
    !finditer(&decl, clean, opening, end).is_empty()
}

/// The donation of one fenced constant local to `donor` in `source`, at each hoist place.
fn donate(source: &[char], name: &[char], donor: &[char]) -> Vec<Text> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = matching_close(&clean, opening) else { return vec![] };
    let fence = re(r"do\s*\{\s*([A-Za-z_]\w*)\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+))\s*;\s*\}\s*while\s*\(\s*0\s*\)\s*;[ \t]*");
    let mut out = vec![];
    for m in finditer(&fence, &clean, opening, end) {
        let (fs, fe) = (m[0].unwrap(), m[1].unwrap());
        let local: Text = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
        let value: Text = clean[m[4].unwrap()..m[5].unwrap()].to_vec();
        if local == donor || !integer_local(&clean, opening, end, donor) {
            continue;
        }
        let Some(block) = enclosing_open(&clean, opening, fs) else { continue };
        let Some(block_end) = matching_close(&clean, block) else { continue };
        // The local: one declaration at the top, the fence, and its reads in the rest of this block, nothing else.
        let all = words(&clean, &local, opening, end);
        let uses: Vec<usize> = all.iter().copied().filter(|&p| p >= fe && p < block_end).collect();
        if uses.is_empty() || all.len() != uses.len() + 2 {
            continue;
        }
        let decl = all.iter().copied().find(|&p| p < fs).unwrap_or(usize::MAX);
        if decl == usize::MAX || enclosing_open(&clean, opening, decl) != Some(opening) {
            continue;
        }
        // The donor is not read in the rest of this block, nor between the hoist place and the fence.
        if !words(&clean, donor, fs, block_end).is_empty() {
            continue;
        }
        let at = statement_start(&clean, fs, opening).unwrap_or(fs);
        let at = at + clean[at..fs].iter().take_while(|c| c.is_whitespace()).count();
        let mut places: Vec<usize> = if at == fs { vec![fs] } else { vec![] };
        if at == fs {
            // The fence opens its statement run: hoist out of an `if` block too.
            if let Some(head) = block_statement_start(&clean, block, opening) {
                if skip_space_back(&clean, fs) == block + 1 {
                    let outer = enclosing_open(&clean, opening, head).unwrap_or(opening);
                    let avoid: [&[char]; 2] = [donor, &local];
                    places.extend(hoist_places(&clean, head, outer + 1, &avoid));
                }
            }
        }
        let indent: Text = {
            let line = clean[..fs].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
            clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect()
        };
        for place in places {
            let place = place + clean[place..].iter().take_while(|c| c.is_whitespace()).count();
            let mut text = source.to_vec();
            for &p in uses.iter().rev() {
                text.splice(p..p + local.len(), donor.iter().copied());
            }
            let mut fence_text: Text = t("do { ");
            fence_text.extend_from_slice(donor);
            fence_text.extend(t(" = "));
            fence_text.extend_from_slice(&value);
            fence_text.extend(t("; } while (0);"));
            if place == fs {
                text.splice(fs..fe, fence_text.iter().copied().chain(t(" ")));
            } else {
                text.splice(fs..fe, std::iter::empty());
                let line = clean[..place].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
                let lead: Text = clean[line..place].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
                let mut insert = fence_text.clone();
                insert.push('\n');
                insert.extend_from_slice(if lead.len() == place - line { &lead } else { &indent });
                text.splice(place..place, insert);
            }
            out.push(text);
        }
    }
    out
}

/// `variants(source, name)`: `[(family, source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut found: Vec<(String, Text)> = vec![];
    let push = |found: &mut Vec<(String, Text)>, text: Text| {
        if text != source && !found.iter().any(|(_, x)| *x == text) {
            found.push((FAMILY.to_string(), text));
        }
    };
    let (_clean, plans) = plans_of(source, name, false);
    for plan in &plans {
        // Split one web of the donor off, then donate; the split web is the one the donor's register does not suit.
        let ks: Vec<usize> = plan.webs.iter().enumerate().filter(|(_, w)| w.2).map(|(k, _)| k).collect();
        for k in ks {
            let alone = plan.webs.iter().enumerate().map(|(i, (m, s, _, f))| (m.clone(), s.clone(), i == k, *f)).collect();
            let p = Plan { decl: plan.decl.clone(), var: plan.var.clone(), webs: alone };
            let split = apply(source, &[&p], false, &mut identifiers(source));
            if split == source {
                continue;
            }
            for child in donate(&split, name, &plan.var) {
                push(&mut found, child);
            }
        }
        for child in donate(source, name, &plan.var) {
            push(&mut found, child);
        }
    }
    found.truncate(LIMIT);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "fenced_constant_web_donor.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&f.chars().collect::<Vec<_>>()), fs(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void size(void *, s16, s16);\n\
void f(u8 *a, u32 k) {\n\
    s32 tmp;\n\
    s32 v;\n\
    u16 h;\n\
    s16 t;\n\
    void *p;\n\
    switch (k) {\n\
    case 7:\n\
        v = *(s32 *) (a + 4) * 0x4B;\n\
        tmp = v;\n\
        tmp = v / 0x1000;\n\
        p = *(void **) (a + 0xEC);\n\
        if (p != NULL) {\n\
            size(p, (s16) tmp, (s16) tmp);\n\
        }\n\
        h = *(u16 *) (a + 0x216);\n\
        tmp = h & 3;\n\
        *(s32 *) a += tmp * 0x3000;\n\
        return;\n\
    case 8:\n\
        *(s32 *) (a + 0x1F4) = 0x1F0;\n\
        p = *(void **) (a + 0xEC);\n\
        if (p != NULL) {\n\
            do { t = 9; } while (0); size(p, t, t);\n\
        }\n\
        return;\n\
    }\n\
}\n";

    /// Children with every run of whitespace removed (the web split rewrites indentation).
    fn texts(source: &str) -> Vec<String> {
        variants(&t(source), &t("f")).into_iter().map(|(_, x)| x.iter().filter(|c| !c.is_whitespace()).collect()).collect()
    }

    fn squash(x: &str) -> String {
        x.chars().filter(|c| !c.is_whitespace()).collect()
    }

    #[test]
    fn splits_a_web_and_donates_the_hoisted_fence() {
        let out = texts(SOURCE);
        let want = out.iter().find(|x| {
            x.contains(&squash("case 8: do { tmp = 9; } while (0); *(s32 *) (a + 0x1F4) = 0x1F0;"))
                && x.contains(&squash("size(p, tmp, tmp);"))
                && !x.contains(&squash("tmp = h & 3;"))
        });
        assert!(want.is_some(), "{out:#?}");
        let w = want.unwrap();
        assert!(!w.contains("t=9"), "{w}");
        assert!(w.contains(&squash("tmp = v / 0x1000;")), "{w}");
    }

    #[test]
    fn offers_the_in_place_donation_too() {
        let out = texts(SOURCE);
        assert!(out.iter().any(|x| x.contains(&squash("do { tmp = 9; } while (0); size(p, tmp, tmp);"))), "{out:#?}");
    }

    #[test]
    fn never_donates_to_a_pointer() {
        assert!(texts(SOURCE).iter().all(|x| !x.contains("do{p=9")));
    }

    #[test]
    fn hoists_in_a_one_line_run_too() {
        let source = SOURCE.replace("0x1F0;\np =", "0x1F0; p =");
        assert_ne!(source, SOURCE);
        assert!(texts(&source).iter().any(|x| x.contains(&squash("case 8: do { tmp = 9; } while (0); *(s32 *)"))));
    }

    #[test]
    fn leaves_a_fence_local_used_elsewhere() {
        let source = SOURCE.replace("return;\n}\n}", "t = 1;\nreturn;\n}\n}");
        assert_ne!(source, SOURCE);
        assert!(texts(&source).iter().all(|x| !x.contains("tmp=9")), "{:#?}", texts(&source));
    }
}
