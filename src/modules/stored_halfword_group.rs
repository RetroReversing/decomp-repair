//! Rust-only repair: word locals whose every read is a 16-bit store, made halfwords together.
//!
//! ```text
//! s32 rg, rg0;                          u16 rg, rg0;
//! rg = (r & ~0xFF) + g / 256;           rg = (r & ~0xFF) + g / 256;
//! vtx->rg = rg;                  ->     vtx->rg = rg;
//! rg0 = rg;                             rg0 = rg;
//! ```
//!
//! Every read of such a local ends in a halfword (a 16-bit field, a `*(u16 *)` store, a cast, or a copy to
//! another local of the group), so the low 16 bits are all that is ever used and the rewrite cannot change
//! what the program does.
//!
//! Why together (SN GCC 2.7.2 `-G0 -mips3 -O2`, a 1,071-instruction text-strip renderer): a halfword local gets
//! its value through a second insn, so the first scheduler no longer treats the sum as the register's only set and
//! orders the block as the target does. Narrowing one of two linked locals leaves an `andi` in the copy between them
//! (235 -> 200); narrowing both is exact (235 -> 0).
//!
//! `loop_halfword_web_split` also gives the loop's use of a reused word local a halfword of its own. That split alone
//! was worse there (115 -> 235), so a greedy search never reached the exact child; the two edits come as one (115 -> 0).
//!
//! `local_width_group` narrows linked locals only when each already carries a cast, which these do not.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stored_halfword_group",
    families: &["stored_halfword_group", "loop_halfword_web_split"],
    needs: &["source", "name", "header"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "stored_halfword_group";
const FAMILY_SPLIT: &str = "loop_halfword_web_split";
const LIMIT: usize = 10;
const WORDS: [&str; 4] = ["s32", "u32", "int", "long"];
const HALVES: [&str; 4] = ["s16", "u16", "short", "ushort"];

#[derive(Clone)]
struct Token {
    start: usize,
    end: usize,
    text: String,
}

/// One declared scalar: where its declaration statement is and the other names in it.
struct Declared {
    first: usize,
    last: usize,
    names: Vec<(String, usize, usize)>,
}

#[derive(PartialEq)]
enum Use {
    Write,
    Halfword,
    Copy(String),
    Other,
}

fn is_ident(t: &str) -> bool {
    t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

fn tokens(clean: &[char], a: usize, b: usize) -> Vec<Token> {
    let r = re(r"[A-Za-z_]\w*|\d[\w.]*|->|\+\+|--|<<=|>>=|&&|\|\||<<|>>|[-+*/%&|^=!<>]=|[^\s\w]");
    r.find_all(&clean[a..b])
        .iter()
        .map(|m| {
            let (s, e) = (a + m[0].unwrap(), a + m[1].unwrap());
            Token { start: s, end: e, text: clean[s..e].iter().collect() }
        })
        .collect()
}

fn at(t: &[Token], i: usize) -> &str {
    t.get(i).map_or("", |x| x.text.as_str())
}

fn before(t: &[Token], i: usize, n: usize) -> &str {
    if i >= n { at(t, i - n) } else { "" }
}

/// The plain declarations (`type a, b = x;`) of one of `types`, with the names each one makes.
fn declarations(t: &[Token], types: &[&str]) -> Vec<Declared> {
    let mut out = vec![];
    for i in 0..t.len() {
        if !types.contains(&at(t, i)) || !matches!(before(t, i, 1), "{" | "}" | ";" | "unsigned") || !is_ident(at(t, i + 1)) {
            continue;
        }
        let (mut j, mut depth, mut names, mut ok) = (i + 1, 0i32, vec![], true);
        let mut expect = true;
        while j < t.len() {
            match at(t, j) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                ";" if depth == 0 => break,
                "," if depth == 0 => {
                    expect = true;
                    j += 1;
                    continue;
                }
                _ => {}
            }
            if expect {
                if !is_ident(at(t, j)) || !matches!(at(t, j + 1), "," | ";" | "=") {
                    ok = false;
                    break;
                }
                names.push((at(t, j).to_string(), t[j].start, t[j].end));
                expect = false;
            }
            j += 1;
        }
        if ok && j < t.len() {
            let first = if before(t, i, 1) == "unsigned" { i - 1 } else { i };
            out.push(Declared { first, last: j, names });
        }
    }
    out
}

/// The bodies of every struct and union without nested braces, one after another.
fn records(text: &[char]) -> Text {
    let r = re(r"\b(?:struct|union)\b\s*(?:[A-Za-z_]\w*\s*)?\{([^{}]*)\}");
    r.find_all(text).iter().flat_map(|m| [&['\n'][..], &text[m[2].unwrap()..m[3].unwrap()]].concat()).collect()
}

/// Whether `field` is 16-bit in every record that has a field of that name.
fn halfword_field(all: &[char], field: &str) -> bool {
    let r = re(&format!(
        r"\b([A-Za-z_]\w*)\s+(?:[A-Za-z_]\w*(?:\[[^\]]*\])?\s*,\s*)*{field}\s*(?:,\s*[A-Za-z_]\w*(?:\[[^\]]*\])?\s*)*;"
    ));
    let types: Vec<String> =
        r.find_all(all).iter().map(|m| all[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect();
    !types.is_empty() && types.iter().all(|t| HALVES.contains(&t.as_str()))
}

fn classify(t: &[Token], i: usize, all: &[char]) -> Use {
    let (prev, next) = (before(t, i, 1), at(t, i + 1));
    if next == "=" && matches!(prev, "{" | "}" | ";" | "else" | ":" | ")") {
        return Use::Write;
    }
    if prev == ")" && HALVES.contains(&before(t, i, 2)) && before(t, i, 3) == "(" {
        return Use::Halfword;
    }
    if prev != "=" || next != ";" {
        return Use::Other;
    }
    let mut a = i - 1;
    while a > 0 && !matches!(at(t, a - 1), "{" | "}" | ";") {
        a -= 1;
    }
    let left = &t[a..i - 1];
    if left.iter().any(|x| x.text == "=" || x.text == ":" || x.text == "?") || left.is_empty() {
        return Use::Other;
    }
    if left.len() == 1 && is_ident(&left[0].text) {
        return Use::Copy(left[0].text.clone());
    }
    let n = left.len();
    if n >= 3 && matches!(left[n - 2].text.as_str(), "->" | ".") && halfword_field(all, &left[n - 1].text) {
        return Use::Halfword;
    }
    // `*(u16 *)p`: the whole left side is the cast store.
    if n > 5
        && left[0].text == "*"
        && left[1].text == "("
        && HALVES.contains(&left[2].text.as_str())
        && left[3].text == "*"
        && left[4].text == ")"
    {
        return Use::Halfword;
    }
    Use::Other
}

struct Function {
    t: Vec<Token>,
    wide: Vec<Declared>,
    declared: Vec<String>,
    halves: Vec<String>,
}

fn function(clean: &[char], a: usize, b: usize) -> Function {
    let t = tokens(clean, a, b);
    let wide: Vec<Declared> =
        declarations(&t, &WORDS).into_iter().filter(|d| before(&t, d.first, 1) != "volatile").collect();
    let halves = declarations(&t, &HALVES).iter().flat_map(|d| d.names.iter().map(|n| n.0.clone())).collect();
    // Every `type name` in the function, so a name with a second declaration (another scope) is left alone.
    let mut declared = vec![];
    for i in 1..t.len() {
        if is_ident(&t[i].text)
            && matches!(at(&t, i + 1), ";" | "," | "=" | "[" | ")")
            && (is_ident(at(&t, i - 1)) || at(&t, i - 1) == "*")
            && !matches!(at(&t, i - 1), "return" | "else" | "case" | "goto" | "sizeof")
        {
            declared.push(t[i].text.clone());
        }
    }
    for d in &wide {
        declared.extend(d.names.iter().skip(1).map(|n| n.0.clone()));
    }
    Function { t, wide, declared, halves }
}

impl Function {
    fn uses(&self, name: &str) -> Vec<usize> {
        (0..self.t.len())
            .filter(|&i| self.t[i].text == name && !matches!(before(&self.t, i, 1), "." | "->"))
            .filter(|&i| {
                !self.wide.iter().any(|d| d.names.iter().any(|n| n.1 == self.t[i].start))
            })
            .collect()
    }

    /// The groups of word locals that copy one another and are otherwise read only as halfwords.
    fn groups(&self, all: &[char]) -> Vec<Vec<String>> {
        let mut good: Vec<(String, Vec<String>, bool)> = vec![];
        for d in &self.wide {
            for (name, _, _) in &d.names {
                if self.declared.iter().filter(|x| *x == name).count() > 1 || good.iter().any(|g| g.0 == *name) {
                    continue;
                }
                let (mut copies, mut stored, mut ok) = (vec![], false, true);
                for i in self.uses(name) {
                    match classify(&self.t, i, all) {
                        Use::Write => {}
                        Use::Halfword => stored = true,
                        Use::Copy(to) if self.halves.contains(&to) => stored = true,
                        Use::Copy(to) => copies.push(to),
                        Use::Other => ok = false,
                    }
                }
                if ok {
                    good.push((name.clone(), copies, stored));
                }
            }
        }
        loop {
            let names: Vec<String> = good.iter().map(|g| g.0.clone()).collect();
            let kept: Vec<_> = good.iter().filter(|g| g.1.iter().all(|c| names.contains(c))).cloned().collect();
            if kept.len() == good.len() {
                break;
            }
            good = kept;
        }
        let mut out: Vec<Vec<String>> = vec![];
        for (name, copies, _) in &good {
            let mut group = vec![name.clone()];
            group.extend(copies.iter().cloned());
            let (touching, rest): (Vec<_>, Vec<_>) = out.into_iter().partition(|g| g.iter().any(|x| group.contains(x)));
            for g in touching {
                group.extend(g);
            }
            group.sort();
            group.dedup();
            out = rest;
            out.push(group);
        }
        out.retain(|g| good.iter().any(|x| x.2 && g.contains(&x.0)));
        out
    }

    /// `names` declared `half`; the names left in a shared declaration keep its type.
    fn narrow(&self, source: &[char], names: &[String], half: &str) -> Text {
        let mut edits = vec![];
        for d in &self.wide {
            if !d.names.iter().any(|n| names.contains(&n.0)) {
                continue;
            }
            let (a, b) = (self.t[d.first].start, self.t[d.last].end);
            let kind = &source[a..self.t[d.first + usize::from(self.t[d.first].text == "unsigned")].end];
            let mut text = vec![];
            for (k, n) in d.names.iter().enumerate() {
                let stop = d.names.get(k + 1).map_or(self.t[d.last].start, |m| m.1);
                let piece: String = source[n.1..stop].iter().collect();
                let piece = piece.trim_end().trim_end_matches(',').trim_end();
                if k > 0 {
                    text.push(' ');
                }
                text.extend(if names.contains(&n.0) { cs(half) } else { kind.to_vec() });
                text.extend(cs(&format!(" {piece};")));
            }
            edits.push((a, b, text));
        }
        edit(source, &edits)
    }

    fn closing(&self, open: usize) -> Option<usize> {
        let mut depth = 0;
        for i in open..self.t.len() {
            match at(&self.t, i) {
                "{" => depth += 1,
                "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The `{` and `}` of every `for`, `while` and `do` body.
    fn loops(&self) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for i in 0..self.t.len() {
            let mut j = i + 1;
            match at(&self.t, i) {
                "do" => {}
                "for" | "while" => {
                    let mut depth = 0;
                    while j < self.t.len() {
                        match at(&self.t, j) {
                            "(" => depth += 1,
                            ")" => depth -= 1,
                            _ => {}
                        }
                        j += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                _ => continue,
            }
            if at(&self.t, j) == "{" {
                if let Some(end) = self.closing(j) {
                    out.push((j, end));
                }
            }
        }
        out
    }

    /// Whether token `i`, the first use of `name` in the block opened at `open`, sets it before every other use up to
    /// token `last`: an assignment with nothing conditional in its statement, in a block that holds them all.
    fn sets_first(&self, open: usize, i: usize, last: usize, name: &str) -> bool {
        if at(&self.t, i + 1) != "=" {
            return false;
        }
        let mut holders = vec![];
        for j in open + 1..i {
            match at(&self.t, j) {
                "{" => holders.push(j),
                "}" => {
                    holders.pop();
                }
                _ => {}
            }
        }
        // A conditional block is fine when every other use up to `last` is in it too, after the set. A `case`
        // after the set could jump past it.
        if let Some(&holder) = holders.iter().rfind(|&&j| !matches!(at(&self.t, j - 1), "{" | "}" | ";")) {
            if self.closing(holder).is_none_or(|end| end < last)
                || (i..last).any(|j| matches!(at(&self.t, j), "case" | "default"))
            {
                return false;
            }
        }
        let a = (open..i).rev().find(|&j| matches!(at(&self.t, j), "{" | "}" | ";")).map_or(open, |j| j + 1);
        let b = (i..self.t.len()).find(|&j| at(&self.t, j) == ";").unwrap_or(self.t.len());
        !(a..b).any(|j| {
            matches!(at(&self.t, j), "if" | "while" | "for" | "switch" | "case" | "default" | "else" | "do" | "&&" | "||" | "?" | ":")
        }) && !(i + 1..b).any(|j| at(&self.t, j) == name)
    }

    /// Word locals reused in a loop for a value that is only stored as a halfword: the loop's uses, renamed.
    fn splits(&self, source: &[char], all: &[char]) -> Vec<(String, Text)> {
        // A jump could enter the loop, or leave it with the shared value.
        if self.t.iter().any(|x| x.text == "goto") {
            return vec![];
        }
        let (loops, mut out) = (self.loops(), vec![]);
        for d in &self.wide {
            for (name, _, _) in &d.names {
                if self.declared.iter().filter(|x| *x == name).count() > 1 {
                    continue;
                }
                let uses = self.uses(name);
                for &(open, close) in &loops {
                    let inside: Vec<usize> = uses.iter().copied().filter(|&i| open < i && i < close).collect();
                    if inside.len() < 2
                        || uses.iter().any(|&i| i > close)
                        || !uses.iter().any(|&i| i < open)
                        || !self.sets_first(open, inside[0], *inside.last().unwrap(), name)
                        || inside.iter().any(|&i| classify(&self.t, i, all) == Use::Other)
                    {
                        continue;
                    }
                    // An outer loop comes back with the value unless it sets the local first itself.
                    if loops.iter().any(|&(a, b)| {
                        a < open && close < b && {
                            let first = uses.iter().copied().find(|&i| a < i).unwrap();
                            let last = uses.iter().copied().rfind(|&i| i < b).unwrap();
                            first > open || !self.sets_first(a, first, last, name)
                        }
                    }) {
                        continue;
                    }
                    let mut fresh = format!("{name}_half");
                    while self.t.iter().any(|x| x.text == fresh) {
                        fresh.push('_');
                    }
                    let mut edits = vec![(self.t[open].end, self.t[open].end, cs(&format!("\n    s32 {fresh};")))];
                    edits.extend(inside.iter().map(|&i| (self.t[i].start, self.t[i].end, cs(&fresh))));
                    out.push((fresh, edit(source, &edits)));
                }
            }
        }
        out
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let Some(part) = view(source, name) else { return out };
    if part.body().contains(&'#') {
        return out;
    }
    let f = function(&part.clean, part.opening, part.end);
    let mut push = |family: &str, text: Text| {
        if text != source && out.len() < LIMIT && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(family), text));
        }
    };
    let all = [records(&blank(header)), records(&part.clean)].concat();
    let groups = f.groups(&all);
    let every: Vec<String> = groups.concat();
    if every.len() > 1 {
        for half in ["u16", "s16"] {
            push(FAMILY, f.narrow(source, &every, half));
        }
    }
    for (fresh, text) in f.splits(source, &all) {
        let Some(part) = view(&text, name) else { continue };
        let f = function(&part.clean, part.opening, part.end);
        let groups = f.groups(&all);
        let Some(own) = groups.iter().find(|g| g.contains(&fresh)) else { continue };
        for half in ["u16", "s16"] {
            push(FAMILY_SPLIT, f.narrow(&text, &groups.concat(), half));
            push(FAMILY_SPLIT, f.narrow(&text, own, half));
        }
    }
    if groups.len() > 1 {
        for group in groups.iter().filter(|g| g.len() > 1) {
            for half in ["u16", "s16"] {
                push(FAMILY, f.narrow(source, group, half));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_halfword_group.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { s16 x, y, rg, ba; } Point;\nextern Point *out;\n";

    fn run(body: &str) -> Vec<(String, String)> {
        variants(&cs(body), &cs("f"), &cs(HEAD))
            .into_iter()
            .map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect()))
            .collect()
    }

    #[test]
    fn linked_locals_become_halfwords_together() {
        let got = run("void f(s32 r, s32 n) {\n    s32 rg0, i;\n    s32 rg;\n    rg0 = r;\n    for (i = 0; i < n; i++) {\n        \
                       rg = r + i;\n        out->rg = rg;\n        *(u16 *)&out->ba = rg0;\n        rg0 = rg;\n    }\n}\n");
        assert_eq!(got[0].0, FAMILY);
        assert!(got[0].1.contains("u16 rg0; s32 i;\n    u16 rg;"), "{}", got[0].1);
        assert!(got[1].1.contains("s16 rg0; s32 i;\n    s16 rg;"));
    }

    #[test]
    fn a_local_read_as_a_word_keeps_its_group_wide() {
        // `rg0` reaches a call argument, so its upper bits matter, and so do those of `rg` that it copies.
        assert!(run("void f(s32 r) {\n    s32 rg;\n    s32 rg0;\n    rg = r;\n    out->rg = rg;\n    rg0 = rg;\n    use(rg0);\n}\n")
            .is_empty());
        // A field some struct declares as a word is no evidence.
        assert!(run("typedef struct { s32 rg; } Wide;\nvoid f(s32 r) {\n    s32 a;\n    s32 b;\n    a = r;\n    b = a;\n    \
                     out->rg = a;\n    out->rg = b;\n}\n")
        .is_empty());
    }

    const REUSED: &str = "void f(s32 r, s32 n) {\n    s32 a;\n    s32 last;\n    s32 i;\n    a = r;\n    use(a);\n    last = 0;\n    \
                          for (i = 0; i < n; i++) {\n        a = r + i;\n        out->rg = a;\n        out->ba = last;\n        last = a;\n    }\n";

    #[test]
    fn a_reused_word_is_split_at_the_loop_and_narrowed() {
        let got = run(&format!("{REUSED}}}\n"));
        assert_eq!(got[0].0, FAMILY_SPLIT, "{got:?}");
        let text = &got[0].1;
        assert!(text.contains("s32 a;\n    u16 last;") && text.contains("use(a);"), "{text}");
        assert!(text.contains("u16 a_half;") && text.contains("last = a_half;"), "{text}");
    }

    #[test]
    fn a_value_that_outlives_the_loop_is_not_split() {
        assert!(run(&format!("{REUSED}    use(a);\n}}\n")).iter().all(|g| g.0 != FAMILY_SPLIT));
        // The next pass of an outer loop would read what the inner loop left in `a`.
        let outer = REUSED.replace("    a = r;\n    use(a);", "    a = r;\n    while (more()) {\n    use(a);");
        assert!(run(&format!("{outer}    }}\n}}\n")).iter().all(|g| g.0 != FAMILY_SPLIT));
        // Set under a condition that does not cover the inner loop: the loop's own value could be read next pass.
        let guarded = REUSED.replace("    a = r;\n    use(a);", "    while (more()) {\n    if (r) { a = r; }\n    use(a);");
        assert!(run(&format!("{guarded}    }}\n}}\n")).iter().all(|g| g.0 != FAMILY_SPLIT));
    }

    #[test]
    fn an_outer_loop_whose_block_sets_the_word_first_is_split() {
        let boxes = REUSED.replace("    a = r;\n    use(a);", "    while (more()) {\n    if (r) {\n    switch (n) { case 1: go(); break; default: stop(); }\n    a = r;\n    use(a);");
        assert!(run(&format!("{boxes}    }}\n    }}\n}}\n")).iter().any(|g| g.0 == FAMILY_SPLIT));
    }
}
