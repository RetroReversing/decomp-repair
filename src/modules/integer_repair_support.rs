//! integer_repair_support.py: small, conservative C spans shared by integer repair hypotheses (the hub ~1,280 modules
//! import). Texts are `&[char]`, every index a code-point offset. `View` is the Python dataclass; `Decl` stands for the
//! `re.Match` of `DECL` that `locals_for` returns (`start`, `end`, and the groups `type`/`name` as spans of `clean`).
//! Python generators (`refs`, `calls`) and the `lru_cache` on `_view` are plain `Vec`s and no cache.
//! Edits (`edit`) take non-negative offsets (`usize`); Python would also accept negative ones, which no caller passes.
//! `split_args` is the pure-Python loop (the typed kernel gives the same answers).
use super::csource::{blank, find, sub_with};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::{py_isalnum, py_isspace};
use std::collections::BTreeSet;

pub use super::pattern_repairs::py_int;

/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `INTEGER`: the integer type spellings.
pub const INTEGER: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int)";
/// `NUMBER`: a decimal or hex literal with its suffix.
pub const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";

type Text = Vec<char>;

/// `DECL`: `type name;` with groups 1 = type, 2 = name.
pub fn decl_regex() -> Regex {
    re(&format!(r"\b({INTEGER})\s+({IDENT})\s*;"))
}

/// `View`: a function located in `source`; `clean` is the comment-blanked source, `opening` the `{` of its body,
/// `end` just past its closing brace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub source: Text,
    pub clean: Text,
    pub opening: usize,
    pub end: usize,
}

impl View {
    /// `View.body`: `clean[opening+1:end-1]`.
    pub fn body(&self) -> &[char] {
        slice(&self.clean, self.opening + 1, self.end.saturating_sub(1))
    }
}

/// `view(source, name)`: the function's `View`, `None` when it is absent, has no plain body, contains `#` in its body,
/// or the file has C++ markers (`::`, `template`, `namespace`). `class` is none: a C++ candidate that spells its records so is
/// read as one that says `struct`, and refusing it gave such a file no rule at all.
pub fn view(source: &[char], name: &[char]) -> Option<View> {
    let key: String = std::iter::once("integer_repair_support.view\u{0}").flat_map(|s| s.chars()).chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || view_uncached(source, name))
}

fn view_uncached(source: &[char], name: &[char]) -> Option<View> {
    let span_ = find(source, name)?;
    let clean = blank(source);
    let region = slice(&clean, span_.0, span_.1);
    let definition = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", escape(name).iter().collect::<String>())).search(region, 0);
    let opening = match definition {
        Some(d) => span_.0 + d[1].unwrap() - 1,
        None => return None,
    };
    if slice(&clean, opening, span_.1).contains(&'#') || re(r"::|\b(?:template|namespace)\b").search(&clean, 0).is_some() {
        return None;
    }
    Some(View { source: source.to_vec(), clean, opening, end: span_.1 })
}

/// Where each identifier of `text` starts, and which of them follow a `&`. A module asks about every local of a function in
/// turn; scanning the body again for each took minutes on a source with thousands of them.
pub struct Words {
    pub at: std::collections::HashMap<Text, Vec<usize>>,
    after_amp: std::collections::HashSet<Text>,
}

impl Words {
    /// Whether some `&` stands before `name`: without one, no search for its address can find it.
    pub fn after_amp(&self, name: &[char]) -> bool {
        self.after_amp.contains(name)
    }
}

pub fn words(text: &[char]) -> std::rc::Rc<Words> {
    crate::index::cached(text, "integer_repair_support.words", || {
        let id = |c: char| c.is_alphanumeric() || c == '_';
        let mut found = Words { at: Default::default(), after_amp: Default::default() };
        let (mut i, mut amp) = (0, false);
        while i < text.len() {
            if id(text[i]) {
                let start = i;
                while i < text.len() && id(text[i]) {
                    i += 1;
                }
                let word = text[start..i].to_vec();
                if amp {
                    found.after_amp.insert(word.clone());
                }
                found.at.entry(word).or_default().push(start);
                amp = false;
                continue;
            }
            if !text[i].is_whitespace() {
                amp = text[i] == '&';
            }
            i += 1;
        }
        std::rc::Rc::new(found)
    })
}

/// A macro that receives a local can turn an apparent value read into an
/// address escape. Check the arguments without expanding their spelling.
pub fn macro_argument_mentions(context: &[char], body: &[char], local: &crate::pyre::Regex) -> bool {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\b"));
    let macros: BTreeSet<Text> = finditer(&define, context, 0, context.len()).iter()
        .map(|m| group(context, m, 1).to_vec()).collect();
    let invocation = re(&format!(r"\b({IDENT})\s*\("));
    finditer(&invocation, body, 0, body.len()).iter().any(|site| {
        if !macros.contains(group(body, site, 1)) {
            return false;
        }
        let open = span(site, 0).1 - 1;
        close_paren(body, open).is_none_or(|end| local.search(&body[open + 1..end - 1], 0).is_some())
    })
}

/// `make()` kept in the shared index of `part.source`, under `key` and the view's span, when `part` is that source's own view
/// (its `clean` is `blank(source)`); computed directly for any other view (`view_with_defines` blanks its defines too).
pub fn view_cached<T: Clone + 'static>(part: &View, key: &str, make: impl FnOnce() -> T) -> T {
    if part.source.len() < crate::index::MIN_LEN || part.clean != blank(&part.source) {
        return make();
    }
    crate::index::cached(&part.source, &format!("{key}\u{0}{}\u{0}{}", part.opening, part.end), make)
}

/// `view` that also takes a body holding one-line `#define`s and `#undef`s (an agent's `#define spA0 (&img)` beside
/// its locals):
/// those lines are blanked in `clean`, so a rewrite matching statements never sees them, and their texts come back
/// so a rewrite that removes or retypes a local can decline when a macro reads it. Any other directive, or a
/// continued (`\\`) define, still declines like `view`.
/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn view_with_defines(source: &[char], name: &[char]) -> Option<(View, Vec<String>)> {
    let key: String = "integer_repair_support.view_with_defines".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).collect();
    crate::index::cached(source, &key, || view_with_defines_uncached(source, name))
}

fn view_with_defines_uncached(source: &[char], name: &[char]) -> Option<(View, Vec<String>)> {
    if let Some(part) = view(source, name) {
        return Some((part, vec![]));
    }
    let span_ = find(source, name)?;
    let mut clean = blank(source);
    let region = slice(&clean, span_.0, span_.1);
    let definition = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", escape(name).iter().collect::<String>())).search(region, 0)?;
    let opening = span_.0 + definition[1].unwrap() - 1;
    if re(r"::|\b(?:template|namespace)\b").search(&clean, 0).is_some() {
        return None;
    }
    let mut defines = Vec::new();
    let mut at = opening;
    while at < span_.1 {
        let stop = (at..span_.1).find(|&k| clean[k] == '\n').unwrap_or(span_.1);
        let line: String = clean[at..stop].iter().collect();
        if line.contains('#') {
            let text: String = source[at..stop].iter().collect();
            let t = text.trim_start();
            let plain = t.starts_with("#define ") || t.starts_with("#undef ");
            if at == opening || !plain || t.trim_end().ends_with('\\') {
                return None;
            }
            defines.push(t.trim_end().to_string());
            for c in clean[at..stop].iter_mut() {
                *c = ' ';
            }
        }
        at = stop + 1;
    }
    Some((View { source: source.to_vec(), clean, opening, end: span_.1 }, defines))
}

/// Whether `word` appears as a whole identifier in any of `defines`.
pub fn defines_mention(defines: &[String], word: &str) -> bool {
    defines.iter().any(|d| {
        d.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).skip(2).any(|w| w == word)
    })
}

/// `plain_repair_view(source, name, header)`: only source whose lexical reads and names are visible to the rewrite.
/// Kept in the source's shared index (`crate::index`): many repairs ask it about the same function.
pub fn plain_repair_view(source: &[char], name: &[char], header: &[char]) -> Option<View> {
    let key: String = "integer_repair_support.plain_repair_view".chars().chain(std::iter::once('\u{0}')).chain(name.iter().copied()).chain(std::iter::once('\u{0}')).chain(header.iter().copied()).collect();
    crate::index::cached(source, &key, || plain_repair_view_uncached(source, name, header))
}

fn plain_repair_view_uncached(source: &[char], name: &[char], header: &[char]) -> Option<View> {
    let part = view(source, name)?;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let literals = re(&format!(r"[ \t]+(?:{NUMBER}|\(\(void\s*\*\)\s*0\))\Z"));
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})([^\n]*)")).find_all(&context) {
        let ident = group(&context, &m, 1);
        let body = rstrip(group(&context, &m, 2));
        if literals.match_at(body, 0).is_none() {
            macros.insert(ident.to_vec());
        }
    }
    let ident_re = re(IDENT);
    if ident_re.find_all(part.body()).iter().any(|m| macros.contains(group(part.body(), m, 0)))
        || re_m(r"\b(?:asm|__asm__|goto|volatile)\b|^\s*#\s*include\b").search(&context, 0).is_some()
    {
        return None;
    }
    Some(part)
}

/// `_address_taken(body, name)`: whether `&name` appears as an address-of. A binary `a & name` is not; `(T *)&name`
/// and `(T)&name` are, and so is a parenthesised lone name (it may be a cast).
pub fn address_taken(body: &[char], name: &[char]) -> bool {
    // only a name some `&` stands before can have its address taken
    if body.len() >= crate::index::MIN_LEN && name.iter().all(|c| c.is_alphanumeric() || *c == '_') && !words(body).after_amp.contains(name) {
        return false;
    }
    let name_text: String = escape(name).iter().collect();
    let tail_return = re(r"(?:^|[^\w])return$");
    let word_end = re(r"[\w)\]]$");
    let cast = re(r"\s*(?:(?:const|volatile|struct|union|unsigned|signed)\s+)*\w+[\s*]*\Z");
    for hit in re(&format!(r"(?&)\s*{name_text}\b")).find_all(body) {
        let before = rstrip(&body[..hit[0].unwrap()]);
        if before.last() == Some(&'&') {
            continue; // `a && name` is a logical and
        }
        if tail_return.search(before, 0).is_some() || word_end.search(before, 0).is_none() {
            return true;
        }
        if before.last() == Some(&')') {
            let (mut depth, mut at) = (0i64, before.len());
            while at > 0 {
                at -= 1;
                depth += (before[at] == ')') as i64 - (before[at] == '(') as i64;
                if depth == 0 {
                    break;
                }
            }
            if cast.match_at(slice(before, at + 1, before.len() - 1), 0).is_some() {
                return true;
            }
        }
    }
    false
}

/// A match of `DECL`: the whole `type name;` and its two groups (all offsets into `View::clean`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decl {
    pub start: usize,
    pub end: usize,
    pub type_span: (usize, usize),
    pub name_span: (usize, usize),
}

impl Decl {
    fn from_match(m: &[Option<usize>]) -> Decl {
        Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(m, 1), name_span: span(m, 2) }
    }

    /// `decl['name']` read from the view's `clean` text.
    pub fn name<'a>(&self, part: &'a View) -> &'a [char] {
        &part.clean[self.name_span.0..self.name_span.1]
    }

    /// `decl['type']` read from the view's `clean` text.
    pub fn type_<'a>(&self, part: &'a View) -> &'a [char] {
        &part.clean[self.type_span.0..self.type_span.1]
    }
}

/// `locals_for(part)`: ordinary, unescaped scalar declarations; shadows and qualified objects are left to the compiler.
/// Kept in the shared index of the view's source (`view_cached`): many repairs ask it about the same function.
pub fn locals_for(part: &View) -> Vec<Decl> {
    let key = format!("integer_repair_support.locals_for\u{0}{}", String::new());
    view_cached(part, &key, || locals_for_uncached(part))
}

fn locals_for_uncached(part: &View) -> Vec<Decl> {
    let mut found = vec![];
    let mut records: Vec<(usize, usize)> = vec![];
    for record in re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*\{{")).find_all(part.body()) {
        let start = part.opening + 1 + record[1].unwrap() - 1;
        if let Some(end) = close(&part.clean, start, '{', '}') {
            records.push((start, end));
        }
    }
    for m in finditer(&decl_regex(), &part.clean, part.opening + 1, part.end) {
        let decl = Decl::from_match(&m);
        if records.iter().any(|&(start, end)| start < decl.start && decl.start < end) {
            continue;
        }
        let prefix = rstrip(slice(&part.clean, part.opening + 1, decl.start));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let name = decl.name(part);
        // Also notice shadows declared as pointers, qualified objects or for-loop variables.
        let declarations = re(&format!(
            r"\b(?:{INTEGER}|void|float|double)\s*\**\s*{}\s*(?=[;=,\[])",
            escape(name).iter().collect::<String>()
        ))
        .find_all(part.body())
        .len();
        if declarations != 1 || address_taken(part.body(), name) {
            continue;
        }
        found.push(decl);
    }
    found
}

/// `_member_or_goto_before(text, position)`: `text[:position]` ends (past any whitespace) in `.`, `->` or a `goto`.
pub fn member_or_goto_before(text: &[char], mut position: usize) -> bool {
    while position > 0 && py_isspace(text[position - 1]) {
        position -= 1;
    }
    if position > 0 && text.get(position - 1) == Some(&'.') {
        return true;
    }
    if position >= 2 && text[position - 2..position] == ['-', '>'] {
        return true;
    }
    position >= 4
        && text[position - 4..position] == ['g', 'o', 't', 'o']
        && (position == 4 || !(py_isalnum(text[position - 5]) || text[position - 5] == '_'))
}

/// `refs(part, decl)`: the `(start, end)` of each reference to the declared local, outside its declaration, member
/// accesses, `goto` targets and labels.
pub fn refs(part: &View, decl: &Decl) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let label = re(r"\s*:(?!:)");
    let word = re(&format!(r"\b{}\b", escape(decl.name(part)).iter().collect::<String>()));
    word.find_all(clean)
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(s, e)| {
            part.opening < s
                && s < part.end
                && !(decl.start <= s && s < decl.end)
                && !member_or_goto_before(clean, s)
                && label.match_at(clean, e).is_none()
        })
        .collect()
}

/// `edit(source, edits)`: apply `(start, end, replacement)` edits. Non-overlapping edits inside the source are joined
/// in one pass; anything else is applied last-edit-first as the old code did.
pub fn edit(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered: Vec<Edit> = edits.to_vec();
    ordered.sort();
    let (mut position, mut pieces): (usize, Text) = (0, vec![]);
    let mut clean_pass = true;
    for (start, end, replacement) in &ordered {
        if *start < position || *end < *start || *end > source.len() {
            clean_pass = false;
            break;
        }
        pieces.extend_from_slice(&source[position..*start]);
        pieces.extend_from_slice(replacement);
        position = *end;
    }
    if clean_pass {
        pieces.extend_from_slice(&source[position..]);
        return pieces;
    }
    let mut text = source.to_vec();
    for (start, end, replacement) in ordered.iter().rev() {
        let mut out = slice(&text, 0, *start).to_vec();
        out.extend_from_slice(replacement);
        out.extend_from_slice(slice_from(&text, *end));
        text = out;
    }
    text
}

/// `split_plain_declarations(source, name, header='')`: expose ordinary comma declarations to scalar analysis without
/// moving scopes or lines.
pub fn split_plain_declarations(source: &[char], name: &[char], header: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&both)
        .iter()
        .map(|m| group(&both, m, 1).to_vec())
        .collect();
    let mut changes: Vec<Edit> = vec![];
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*,\s*{IDENT})+)\s*;"));
    let comma = re(r",(\s*)");
    let ident = re(IDENT);
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let prefix = rstrip(slice(&part.clean, part.opening + 1, hs));
        if let Some(&last) = prefix.last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let whole = &part.clean[hs..he];
        if ident.find_all(whole).iter().any(|m| macros.contains(group(whole, m, 0))) {
            continue;
        }
        let (ns, ne) = span(&hit, 2);
        let kind = group(&part.clean, &hit, 1).to_vec();
        let names = sub_with(&comma, slice(source, ns, ne), |t, m| {
            let mut r = vec![';'];
            r.extend_from_slice(group(t, m, 1));
            r.extend_from_slice(&kind);
            r.push(' ');
            r
        });
        let mut replacement = kind.clone();
        replacement.push(' ');
        replacement.extend(names);
        replacement.push(';');
        changes.push((hs, he, replacement));
    }
    edit(source, &changes)
}

/// `integer(text)`: the value of a decimal or `0x` hex literal, its `u`/`l` suffixes dropped. `None`: Python's `int`
/// raises (not a number) or the value does not fit an `i128`.
pub fn integer(text: &[char]) -> Option<i128> {
    // `re.sub('[uUlL]+$', '', text)`: `$` also matches before a final newline
    let t = super::csource::sub(&re(r"[uUlL]+$"), text, &[]);
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    py_int(&t, if hex { 16 } else { 10 })
}

/// `split_args(text)`: the `(start, end)` of each top-level comma-separated argument (brackets `([{` nest).
pub fn split_args(text: &[char]) -> Vec<(usize, usize)> {
    let (mut start, mut depth) = (0usize, 0i64);
    let mut result = vec![];
    for (pos, &c) in text.iter().enumerate() {
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            result.push((start, pos));
            start = pos + 1;
        }
    }
    if text.iter().any(|&c| !py_isspace(c)) {
        result.push((start, text.len()));
    }
    result
}

/// `calls(part, name)`: for each call `name(...)` in the body (not a member, not part of a longer name) the
/// `(start, end)` of the text between its parentheses.
/// Kept in the shared index of the view's source (`view_cached`): many repairs ask it about the same function.
pub fn calls(part: &View, name: &[char]) -> Vec<(usize, usize)> {
    let key = format!("integer_repair_support.calls\u{0}{}", name.iter().collect::<String>());
    view_cached(part, &key, || calls_uncached(part, name))
}

fn calls_uncached(part: &View, name: &[char]) -> Vec<(usize, usize)> {
    let region = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let pattern = re(&format!(r"(?<![\w.>]){}\s*\(", escape(name).iter().collect::<String>()));
    let mut out = vec![];
    for hit in pattern.find_all(region) {
        let start = part.opening + 1 + hit[1].unwrap();
        if let Some(end) = close_paren(&part.clean, start - 1) {
            out.push((start, end - 1));
        }
    }
    out
}

/// Answers `moddiff` lines for the functions that take and give plain values (see `fmt.rs`). `view`-taking functions are
/// reached through the tests' wrappers, which pass `(source, name)` and answer the same spellings.
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let spans = |v: Vec<(usize, usize)>| list(&v, |(x, y)| tuple(&[x.to_string(), y.to_string()]));
    let view_of = |a: &[&str]| view(&text(a[0]), &text(a[1]));
    Some(match name {
        "integer_repair_support.integer" => match integer(&text(a[0])) {
            Some(v) => i(v),
            None => "ni".to_string(),
        },
        "integer_repair_support.split_args" => spans(split_args(&text(a[0]))),
        "integer_repair_support.split_plain_declarations" => s(&split_plain_declarations(&text(a[0]), &text(a[1]), &text(a[2]))),
        "integer_repair_support.edit" => {
            let edits: Vec<Edit> = items(a[1])
                .iter()
                .map(|e| {
                    let p = items(e);
                    (int(p[0]) as usize, int(p[1]) as usize, text(p[2]))
                })
                .collect();
            if items(a[1]).iter().any(|e| items(e)[..2].iter().any(|x| x.starts_with('-'))) {
                "ni".to_string()
            } else {
                s(&edit(&text(a[0]), &edits))
            }
        }
        "integer_repair_support.view" => match view_of(a) {
            None => "none".to_string(),
            Some(v) => tuple(&[v.opening.to_string(), v.end.to_string(), s(v.body())]),
        },
        "integer_repair_support.plain_repair_view" => match plain_repair_view(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "none".to_string(),
            Some(v) => tuple(&[v.opening.to_string(), v.end.to_string(), s(v.body())]),
        },
        "integer_repair_support._address_taken" => b(address_taken(&text(a[0]), &text(a[1]))),
        "integer_repair_support._member_or_goto_before" => {
            let p = int(a[1]);
            if p < 0 || p as usize > text(a[0]).len() { "ni".to_string() } else { b(member_or_goto_before(&text(a[0]), p as usize)) }
        }
        "integer_repair_support.locals_for" => match view_of(a) {
            None => "none".to_string(),
            Some(v) => list(&locals_for(&v), |d| tuple(&[d.start.to_string(), d.end.to_string(), s(d.name(&v)), s(d.type_(&v))])),
        },
        "integer_repair_support.refs" => match view_of(a) {
            None => "none".to_string(),
            Some(v) => list(&locals_for(&v), |d| spans(refs(&v, d))),
        },
        "integer_repair_support.calls" => match view_of(a) {
            None => "none".to_string(),
            Some(v) => spans(calls(&v, &text(a[2]))),
        },
        _ => return None,
    })
}

/// Whether the statement at `clean[start..end]` runs on every path to `at` (a later position in the same function), read
/// from the text of structured C: the statement begins a statement of its own (after `;`, `{` or `}`, so not the lone
/// body of an `if`, `else` or loop), no block it sits in closes before `at`, no label lies between them, and no `case`
/// or `default` of the statement's own block (one of a `switch` opened later is reached only through it). `false`
/// whenever that is not sure.
///
/// Two repairs kept wrong programs for want of it (a racing game of the N64's, SN GCC 2.7.2): one read a local's value
/// from its write inside an `if` arm at a read after the arm, and one replaced `1 & 0xFF` by a flag assigned 1 in
/// another branch.
pub fn dominates(clean: &[char], start: usize, end: usize, at: usize) -> bool {
    if end > at || at > clean.len() || start > end {
        return false;
    }
    let before = rstrip(&clean[..start]);
    // A statement of its own, a label (`case 1:`) in front of it included: control reaching the label runs it too.
    let statement_start = |t: &[char]| matches!(t.last(), Some(';') | Some('{') | Some('}'));
    if !statement_start(before) {
        let head = before.iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1);
        let label = re(&format!(r"\s*(?:case\b[^;{{}}?]*|default\s*|{IDENT}\s*):\s*\Z"));
        if before.last() != Some(&':') || label.match_at(before, head).is_none() || before[head..].contains(&'?') {
            return false;
        }
    }
    // The stretch with what nested blocks hold blanked: the statement's own level.
    let mut depth = 0i64;
    let mut own: Text = Vec::with_capacity(at - end);
    for &c in &clean[end..at] {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        own.push(if depth == 0 { c } else { ' ' });
    }
    let between = &clean[end..at];
    re(r"\b(?:case|default)\b").search(&own, 0).is_none()
        && re(r"\bgoto\b").search(between, 0).is_none()
        && re(&format!(r"[;{{}}]\s*(?!default\b){IDENT}\s*:(?!:)")).search(between, 0).is_none()
}

/// Whether `name` is written in `clean[from..to]`: assigned (`=` or a compound assignment), incremented, decremented or
/// its address taken.
pub fn written_in(clean: &[char], name: &[char], from: usize, to: usize) -> bool {
    let n: String = escape(name).iter().collect();
    let write = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ));
    let region = slice(clean, from, to);
    write.search(region, 0).is_some() || address_taken(region, name)
}

#[cfg(test)]
mod word_index_tests {
    use super::*;
    use crate::modules::cs;

    #[test]
    fn the_index_of_words_answers_what_the_searches_did() {
        let body = cs(&format!("{{ i = 1; p->i = a & mask; q . i++; g(& i2, i_2); {} }}", "x = i + x; ".repeat(30)));
        let found = words(&body);
        let at = |n: &str| found.at.get(&cs(n)).map_or(0, |v| v.len());
        // `i2` and `i_2` are words of their own
        assert_eq!((at("i"), at("i2"), at("i_2"), at("x")), (33, 1, 1, 60));
        assert!(found.after_amp(&cs("i2")) && found.after_amp(&cs("mask")) && !found.after_amp(&cs("i")));
        assert!(address_taken(&body, &cs("i2")) && !address_taken(&body, &cs("mask")) && !address_taken(&body, &cs("i")));
    }
}
