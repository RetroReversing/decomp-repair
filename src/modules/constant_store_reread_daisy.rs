//! Adjacent stores of the same constant rewritten as a daisy-chained read-back:
//! `A = K; B = K; C = K;` -> `A = K; B = A; C = B;` (and rooted `A = K; B = A; C = A;`).
//!
//! Under IDO 7.1 `-O2`, three separate stores of a constant (`gMaterialStateCache[9] = -1;
//! gMaterialStateCache[10] = -1; gMaterialStateCache[11] = -1;`) let `uopt` CSE `-1` into a
//! global/argument register (`$a0`) while `ugen` assigns the next temporary register (`$t3`) to
//! the following constant. Writing `B = A; C = B;` (hypothesis, unconfirmed in proprietary IDO
//! source) prevents `uopt` from CSE-ing `-1` into `$a0`, materialises `-1` in `ugen`'s `$t3`,
//! and advances `ugen`'s round-robin temp ring past `$t4`/`$t5` so the following constant lands
//! in `$t6` (`aero-fighters-assaul` `func_802206A0`: 55 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "constant_store_reread_daisy";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

struct Store {
    start: usize,
    end: usize,
    indent: Text,
    dest: Text,
    value: Text,
}

fn as_str(t: &[char]) -> String {
    t.iter().collect()
}

fn whole(dest: &[char]) -> Option<String> {
    let rx = re(&format!(r"^\s*(?:\*\s*\([^()]*\)\s*&\s*)?({IDENT})\s*$"));
    let hit = rx.search(dest, 0)?;
    Some(as_str(group(dest, &hit, 1)))
}

fn names(t: &[char], word: &str) -> bool {
    re(&format!(r"(?<![\w]){word}(?![\w])")).search(t, 0).is_some()
}

fn balanced_parens(t: &[char]) -> bool {
    let mut depth: i32 = 0;
    for &c in t {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn stores(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Store> {
    let value = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
    let rx = re_m(&format!(r"^([ \t]*)([*\w][^;{{}}=!<>?\n]*?)(?<![-+*/%&|^])\s*=\s*({value})\s*;"));
    let decl = re(r"^(?:(?:const|static|volatile|unsigned|signed|struct|register)\s+)*[A-Za-z_]\w*(?:\s*\*)*\s+\**[A-Za-z_]");
    let kw = ["else", "return", "case", "do ", "if", "for", "while", "switch", "goto "];
    let mut out = vec![];
    for hit in finditer(&rx, clean, opening + 1, end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let rest: String = clean[e..end].iter().take_while(|&&c| c != '\n').collect();
        if !rest.trim().is_empty() {
            continue;
        }
        let dest = super::csource::strip(group(source, &hit, 2));
        let dest_str = as_str(dest);
        if dest.is_empty()
            || !balanced_parens(dest)
            || decl.match_at(dest, 0).is_some()
            || kw.iter().any(|p| dest_str.starts_with(p))
            || dest_str.contains("volatile")
        {
            continue;
        }
        out.push(Store {
            start: s,
            end: e,
            indent: group(source, &hit, 1).to_vec(),
            dest: dest.to_vec(),
            value: group(source, &hit, 3).to_vec(),
        });
    }
    out
}

fn fits(dest: &[char], earlier: &[&Text]) -> bool {
    let norm: String = as_str(dest).split_whitespace().collect();
    let mine = whole(dest);
    earlier.iter().all(|other| {
        as_str(other).split_whitespace().collect::<String>() != norm
            && mine.as_ref().map_or(true, |w| !names(other, w))
            && whole(other).map_or(true, |w| !names(dest, &w))
    })
}

fn runs(source: &[char], all: &[Store]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = 0;
    while i < all.len() {
        let value = as_str(&all[i].value);
        let mut j = i + 1;
        while j < all.len()
            && as_str(&all[j].value) == value
            && source[all[j - 1].end..all[j].start].iter().all(|c| c.is_whitespace())
            && fits(&all[j].dest, &all[i..j].iter().map(|s| &s.dest).collect::<Vec<_>>())
        {
            j += 1;
        }
        if j - i >= 2 {
            out.push((i, j));
        }
        i = j.max(i + 1);
    }
    out
}

fn rewrite_run(all: &[Store], i: usize, j: usize, rooted: bool) -> (usize, usize, Text) {
    let mut t: Text = vec![];
    for k in i..j {
        if k > i {
            t.push('\n');
        }
        t.extend_from_slice(&all[k].indent);
        t.extend_from_slice(&all[k].dest);
        t.extend(cs(" = "));
        if k == i {
            t.extend_from_slice(&all[k].value);
        } else if rooted {
            t.extend_from_slice(&all[i].dest);
        } else {
            t.extend_from_slice(&all[k - 1].dest);
        }
        t.push(';');
    }
    (all[i].start, all[j - 1].end, t)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let all = stores(source, &part.clean, part.opening, part.end);
    let found = runs(source, &all);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |o: Text, out: &mut Vec<(Text, Text)>| {
        if o != source && !out.iter().any(|(_, t)| t == &o) {
            out.push((cs(FAMILY), o));
        }
    };
    for &(i, j) in &found {
        push(edit(source, &[rewrite_run(&all, i, j, false)]), &mut out);
    }
    for &(i, j) in &found {
        if j - i >= 3 {
            push(edit(source, &[rewrite_run(&all, i, j, true)]), &mut out);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_reread_daisy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn daisy_and_rooted_reread_for_triple_const_store() {
        let src = "void f(void) {\n    gCache[9] = -1;\n    gCache[10] = -1;\n    gCache[11] = -1;\n}\n";
        let out = run(src);
        assert_eq!(
            out[0],
            "void f(void) {\n    gCache[9] = -1;\n    gCache[10] = gCache[9];\n    gCache[11] = gCache[10];\n}\n"
        );
        assert_eq!(
            out[1],
            "void f(void) {\n    gCache[9] = -1;\n    gCache[10] = gCache[9];\n    gCache[11] = gCache[9];\n}\n"
        );
    }

    #[test]
    fn raw_offset_cast_stores() {
        let src = "void f(void) {\n    *((s32 *) (((char *) (&gC)) + 0x24)) = -1;\n    *((s32 *) (((char *) (&gC)) + 0x28)) = -1;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("0x28)) = *((s32 *) (((char *) (&gC)) + 0x24));"));
    }

    #[test]
    fn declines_declarations_and_different_constants() {
        assert!(run("void f(void) {\n    s32 a = -1;\n    s32 b = -1;\n}\n").is_empty());
        assert!(run("void f(void) {\n    a = -1;\n    b = 0;\n}\n").is_empty());
        assert!(run("void f(void) {\n    volatile s32 x;\n    a = -1;\n    b = -1;\n}\n").is_empty());
    }
}
