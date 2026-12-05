//! switch_arm_label_copy: a label in the middle of a `switch` arm (m2c's `goto block_N; block_N: ...; break;`), its run
//! up to the arm's `break;` copied in place of a `goto` to it from another arm, alone and together with the jumping
//! arm's assignment written the way the label's own arm writes it.
//!
//! Motivated by a 263-instruction N64 mode handler (SN GCC 2.7.2, -O1, 10 -> 0): `case 2` computed a record address
//! and jumped to a label in `case 0/1` that holds the shared call and test. The target's `case 2` had the record
//! address's byte and product in each other's registers (`$v0`/`$v1`); local-alloc ranks a block's quantities by
//! references over life, and the block that ends in the jump has none of the label's run in it, so the product chain
//! outranked the byte. With the run copied into the arm (jump2 cross-jumps the copies back after allocation) the
//! target's registers came, but only once the arm's address was also spelled as its sibling's
//! (`(b * 0x510) + 0xA8 + p`, not a search's `(void *)(b * 0x510 + 0xA8 + (s32) p)`, which reassociates the add): each
//! edit alone was 40, both 0. No label family fired: the run ends in `break;` and the label is not a block's head.
use super::goto_arm_label_copy::{breakable, copy};
use super::join_tail_arm_split_repairs::{blocks, body, gotos, label, Item, Ni, R};
use super::pattern_repairs::{lstrip, re, rstrip, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const FAMILY: &str = "switch_arm_label_copy";
pub const LIMIT: usize = 6;
pub const RUN_LIMIT: usize = 40;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_arm_label_copy",
    families: &["switch_arm_label_copy"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const IDENT: &str = r"[A-Za-z_]\w*";

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A site: the label's item, the run behind it, the host block's items before the label, and the jumps to it.
struct Site {
    item: Item,
    run: Vec<Item>,
    before: Vec<Item>,
    jumps: Vec<(usize, usize)>,
}

fn sites(source: &[char], name: &[char]) -> R<Vec<Site>> {
    let Some((part, end)) = body(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let Some(all) = blocks(clean, part.opening + 1, end - 1)? else { return Ok(vec![]) };
    let case_re = re(r"\b(?:case|default)\b");
    let bad_run = re(&format!(r"\b(?:case|default|while|for|do|switch)\b|(?:^|[;{{}}])\s*{IDENT}\s*:(?!:)"));
    let decl = re(&format!(r"(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}\s+\**\s*{IDENT}\s*(?:=|;|\[)"));
    let ends = re(r"(?:break|return\b[^;]*)\s*;\Z");
    let mut out = vec![];
    for (_, _, items) in all.iter() {
        for k in 1..items.len() {
            let Some(lab) = label(clean, items[k].0, items[k].1) else { continue };
            if lab.is_empty() {
                continue;
            }
            // A mid-arm label: an earlier item of its block is a statement of the same arm (no `case` in between).
            let mut before = vec![];
            for j in (0..k).rev() {
                let t = slice(clean, items[j].0, items[j].1);
                if case_re.match_at(strip(t), 0).is_some() {
                    break;
                }
                before.push(items[j]);
            }
            if before.is_empty() {
                continue;
            }
            let mut run = vec![];
            let mut closed = false;
            for &it in &items[k + 1..] {
                let t = slice(clean, it.0, it.1);
                if bad_run.search(t, 0).is_some() || decl.match_at(t, 0).is_some() {
                    break;
                }
                run.push(it);
                if ends.search(t, 0).is_some() {
                    closed = true;
                    break;
                }
            }
            if !closed || run.len() > RUN_LIMIT {
                continue;
            }
            let (lo, hi) = (items[k].0, run[run.len() - 1].1);
            let owner = breakable(clean, items[k].0);
            let jumps: Vec<(usize, usize)> = gotos(clean, &part, &lab)
                .into_iter()
                .filter(|g| !(before.iter().any(|b| b.0 <= g.start && g.start < b.1) || (lo <= g.start && g.start < hi)))
                .filter(|g| breakable(clean, g.start) == owner)
                .map(|g| (g.start, g.end))
                .collect();
            if jumps.is_empty() {
                continue;
            }
            out.push(Site { item: items[k], run, before, jumps });
        }
    }
    Ok(out)
}

/// An expression with casts, parentheses and blanks taken out: a coarse equality for two spellings of one value.
fn shape(e: &str) -> String {
    let cast = re(&format!(r"\(\s*(?:const\s+|volatile\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}(?:\s*\*)*\s*\)"));
    let mut t: Text = cs(e);
    loop {
        let Some(m) = cast.search(&t, 0) else { break };
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        t.splice(a..b, std::iter::empty());
    }
    t.into_iter().filter(|c| !c.is_whitespace() && *c != '(' && *c != ')').collect()
}

/// `X = E;` or `{ T a; a = E1; X = E2; }` (temporaries inlined): the variable and the value's shape.
fn assigned(text: &str) -> Option<(String, String)> {
    let t = text.trim();
    let one = regex_full(&format!(r"({IDENT})\s*=\s*([^;=][^;]*);"), t);
    if let Some(g) = one {
        return Some((g[0].clone(), shape(&g[1])));
    }
    let inner = t.strip_prefix('{')?.strip_suffix('}')?;
    let stmts: Vec<&str> = inner.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
    let (last, rest) = stmts.split_last()?;
    let (var, mut value) = {
        let g = regex_full(&format!(r"({IDENT})\s*=\s*([^=].*)"), last)?;
        (g[0].clone(), g[1].clone())
    };
    let mut temps: Vec<(String, String)> = vec![];
    for s in rest {
        if let Some(g) = regex_full(&format!(r"(?:{IDENT}\s+)+\**\s*({IDENT})"), s) {
            let _ = g;
            continue;
        }
        if let Some(g) = regex_full(&format!(r"(?:(?:{IDENT}\s+)+\**\s*)?({IDENT})\s*=\s*([^=].*)"), s) {
            temps.push((g[0].clone(), g[1].clone()));
            continue;
        }
        return None;
    }
    for (name, e) in temps.iter().rev() {
        let r = re(&format!(r"\b{name}\b"));
        let mut v: Text = cs(&value);
        let rep: Text = cs(&format!("({e})"));
        while let Some(m) = r.search(&v, 0) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            v.splice(a..b, rep.iter().copied());
        }
        value = st(&v);
    }
    if temps.iter().any(|(n, _)| *n == var) {
        return None;
    }
    Some((var, shape(&value)))
}

fn regex_full(pattern: &str, text: &str) -> Option<Vec<String>> {
    let r = re(&format!(r"(?:{pattern})\Z"));
    let t = cs(text);
    let m = r.match_at(&t, 0)?;
    Some((1..m.len() / 2).filter_map(|i| Some(st(slice(&t, m[2 * i]?, m[2 * i + 1]?)))).collect())
}

/// The jumping arm's statement before `goto`, rewritten as the label arm's assignment of the same value.
fn twin_edit(source: &[char], clean: &[char], name: &[char], site: &Site, jump: (usize, usize)) -> R<Option<Edit>> {
    let Some((part, end)) = body(source, name) else { return Err(Ni) };
    let Some(all) = blocks(&part.clean, part.opening + 1, end - 1)? else { return Ok(None) };
    let mut prev: Option<Item> = None;
    for (_, _, items) in &all {
        if let Some(i) = items.iter().position(|it| it.0 <= jump.0 && jump.1 <= it.1 && strip(slice(clean, it.0, it.1)).starts_with(&cs("goto"))) {
            if i > 0 {
                prev = Some(items[i - 1]);
            }
        }
    }
    let Some(p) = prev else { return Ok(None) };
    let Some((var, value)) = assigned(&st(slice(clean, p.0, p.1))) else { return Ok(None) };
    for b in &site.before {
        let host = st(strip(slice(source, b.0, b.1)));
        let Some((hv, hval)) = assigned(&st(slice(clean, b.0, b.1))) else { continue };
        if hv == var && hval == value && host != st(strip(slice(source, p.0, p.1))) {
            return Ok(Some((p.0, p.1, cs(&host))));
        }
    }
    Ok(None)
}

fn apply(source: &[char], mut edits: Vec<Edit>) -> Text {
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut text = source.to_vec();
    for (a, b, r) in edits {
        text.splice(a..b, r);
    }
    text
}

/// `variants(source, name)`: for each `goto` into a mid-arm label, the run copied over it; and the copy with the
/// jumping arm's assignment in its sibling's spelling (one child: each alone can be worse).
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(&'static str, Text)>> {
    let mut out: Vec<(&'static str, Text)> = vec![];
    let Some((part, _)) = body(source, name) else { return Ok(out) };
    let clean = part.clean.clone();
    for site in sites(source, name)? {
        for &jump in &site.jumps {
            let g = gotos(&clean, &part, &label(&clean, site.item.0, site.item.1).unwrap_or_default())
                .into_iter()
                .filter(|g| g.start == jump.0)
                .collect::<Vec<_>>();
            let twin = twin_edit(source, &clean, name, &site, jump)?;
            // The twin edit comes first in the text, so apply it after the copy (which changes later offsets only).
            let copied = copy(source, name, site.item, &site.run, &g, false)?;
            if copied != source && !out.iter().any(|(_, t)| *t == copied) {
                out.push((FAMILY, copied.clone()));
            }
            if let Some(e) = twin {
                if e.1 <= jump.0 {
                    let both = apply(&copied, vec![e]);
                    if !out.iter().any(|(_, t)| *t == both) {
                        out.insert(0, (FAMILY, both));
                    }
                }
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_arm_label_copy.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1])) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 arg0) {
    s32 sp10[8];
    void *p;
    switch (D->mode) {
    case 2:
        g();
        if (D->mode == 2) {
            { s32 addend; addend = D->idx; p = (void *)(addend * 0x510 + 0xA8 + (s32) D); }
            goto block_11;
        }
        break;
    case 0:
    case 1:
        p = (D->idx * 0x510) + 0xA8 + D;
        h(D);
        goto block_11;
    block_11:
        if (k(sp10) & 0xFF) {
            m(p, sp10[0]);
        }
        break;
    default:
        break;
    }
}
";

    #[test]
    fn copies_the_run_with_and_without_the_sibling_spelling() {
        let v = variants(&cs(SRC), &cs("f")).unwrap();
        let texts: Vec<String> = v.iter().map(|(_, t)| t.iter().collect()).collect();
        let both = texts.iter().find(|t| t.contains("            p = (D->idx * 0x510) + 0xA8 + D;\n")).expect("combined child");
        assert!(!both.contains("addend"));
        assert_eq!(both.matches("m(p, sp10[0]);").count(), 2);
        assert_eq!(both.matches("goto block_11;").count(), 1, "{both}");
        let alone = texts.iter().find(|t| t.contains("addend") && t.matches("m(p, sp10[0]);").count() == 2).expect("copy alone");
        assert!(alone.contains("break;"));
    }

    #[test]
    fn leaves_a_different_value_alone() {
        let src = SRC.replace("+ 0xA8 + (s32) D)", "+ 0xAC + (s32) D)");
        let v = variants(&cs(&src), &cs("f")).unwrap();
        assert!(v.iter().all(|(_, t)| t.iter().collect::<String>().contains("addend")));
        assert!(!v.is_empty());
    }

    #[test]
    fn nothing_without_a_mid_arm_label() {
        let src = "void f(void) {\n    switch (x) {\n    case 1:\n        a();\n        break;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).unwrap().is_empty());
    }
}
