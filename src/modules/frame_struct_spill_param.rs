//! A hand-built frame `struct { T buf[N]; volatile U flag; } v;` whose scalar only ever holds a parameter
//! (`v.flag = param;` once, then read): the struct imitates the spill slot GCC 2.x's reload gives a parameter that got
//! no hard register. The original used the parameter itself and a plain `T buf[K]`, where K is the bytes the code
//! writes (an array is rounded up to the stack alignment, so the spill slot lands right after it).
//!
//! The evidence (SN GCC 2.7.2 `-O1 -g`, a 148-instruction N64 text-line drawer): the target read the flag through
//! `$t0` (reload's register: `lbu $t0,0x7b($sp); sb $t0,0x37($sp)` at entry, `lbu $t0,0x37($sp)` in the loop), and the
//! search had rebuilt that as `struct { u8 chr[15]; volatile u8 mode; }`. The parameter used directly, its block-local
//! copy (`s32 mode = text.mode;`) inlined, and `u8 chr[2]` went 35 -> 15; `chr[15]` kept, the frame grew to 0x70 (42),
//! and with the copy kept the flag got a pseudo of its own (545). `frame_struct_unwrap` declines a used array member,
//! so nothing produced it. The children are the sizes {bytes written, declared} times {copy inlined, kept}.
use super::csource::find;
use super::integer_repair_support::split_args;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape, rx, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_struct_spill_param",
    families: &["frame_struct_spill_param"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "frame_struct_spill_param";
const ID: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The parameter names of `name`'s definition in `text` (the function's own span).
fn parameters(text: &[char], name: &[char]) -> Vec<String> {
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0).search(text, 0);
    let Some(head) = head else { return vec![] };
    let start = head[1].unwrap();
    let (mut depth, mut at) = (1, start);
    while at < text.len() && depth != 0 {
        match text[at] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    let args = &text[start..at.saturating_sub(1)];
    let last = re(&format!(r"({ID})\s*(?:\[[^\]]*\])?\s*$"));
    split_args(args)
        .into_iter()
        .filter_map(|(a, b)| {
            let part = &args[a..b];
            last.search(part, 0).map(|m| st(group(part, &m, 1)))
        })
        .filter(|n| n != "void")
        .collect()
}

fn replace_re(text: &[char], pattern: &str, with: &str) -> Text {
    let r = re(pattern);
    let mut out = vec![];
    let mut at = 0;
    for m in finditer(&r, text, 0, text.len()) {
        let (a, b) = span(&m, 0);
        out.extend_from_slice(&text[at..a]);
        out.extend(cs(with));
        at = b;
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn count(text: &[char], pattern: &str) -> usize {
    finditer(&re(pattern), text, 0, text.len()).len()
}

/// `variants(source, name)`: (family, source) children.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let text = &source[s0..s1];
    let decl = re_m(&format!(
        r"^([ \t]*)struct\s*\{{\s*([A-Za-z_][\w \t]*?)[ \t]+({ID})\s*\[\s*(\d+)\s*\]\s*;\s*(?:volatile\s+)?[A-Za-z_][\w \t]*?[ \t]+({ID})\s*;\s*\}}\s*({ID})\s*;[ \t]*\n"
    ));
    let Some(hit) = decl.search(text, 0) else { return vec![] };
    let (hs, he) = span(&hit, 0);
    let indent = st(group(text, &hit, 1));
    let elem = st(group(text, &hit, 2));
    let array = st(group(text, &hit, 3));
    let Ok(declared) = st(group(text, &hit, 4)).parse::<usize>() else { return vec![] };
    let flag = st(group(text, &hit, 5));
    let var = st(group(text, &hit, 6));
    let rest: Text = [&text[..hs], &text[he..]].concat();
    let (v, f, a) = (st(&escape(&cs(&var))), st(&escape(&cs(&flag))), st(&escape(&cs(&array))));
    // Every use of the struct is `v.flag` or `v.buf`; none takes its address.
    let any = count(&rest, &format!(r"(?<![\w.>]){v}\b"));
    let flags = count(&rest, &format!(r"(?<![\w.>]){v}\s*\.\s*{f}\b"));
    let arrays = count(&rest, &format!(r"(?<![\w.>]){v}\s*\.\s*{a}\b"));
    if any != flags + arrays || flags < 2 || count(&rest, &format!(r"(?&)\s*{v}\b")) > 0 {
        return vec![];
    }
    // `v.flag = param;` exactly once; every other use reads it.
    let params = parameters(text, name);
    let set = re_m(&format!(r"^[ \t]*{v}\s*\.\s*{f}\s*=(?!=)\s*({ID})\s*;[ \t]*\n"));
    let sets = finditer(&set, &rest, 0, rest.len());
    if sets.len() != 1 {
        return vec![];
    }
    let param = st(group(&rest, &sets[0], 1));
    if !params.contains(&param) {
        return vec![];
    }
    let p = st(&escape(&cs(&param)));
    let writes = format!(r"(?<![\w.>]){v}\s*\.\s*{f}\s*(?:[-+*/|&^%]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{v}\s*\.\s*{f}\b");
    let param_writes = format!(r"(?<![\w.>]){p}\s*(?:[-+*/|&^%]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{p}\b|(?&)\s*{p}\b");
    if count(&rest, &writes) != 1 || count(&rest, &param_writes) != 0 {
        return vec![];
    }
    // The bytes the code writes: the largest constant index + 1 when every indexed use is a literal.
    let indexed = finditer(&re(&format!(r"{v}\s*\.\s*{a}\s*\[\s*([^\]]*)\]")), &rest, 0, rest.len());
    let mut sizes = vec![];
    let literal: Vec<Option<usize>> = indexed.iter().map(|m| st(group(&rest, m, 1)).trim().parse::<usize>().ok()).collect();
    if !literal.is_empty() && literal.iter().all(|x| x.is_some()) {
        let used = literal.iter().map(|x| x.unwrap()).max().unwrap() + 1;
        if used < declared {
            sizes.push(used);
        }
    }
    sizes.push(declared);
    // The plain array keeps the member's name unless the function already uses that name.
    let outside: Text = replace_re(&rest, &format!(r"{v}\s*\.\s*{a}\b"), "");
    let local = if count(&outside, &format!(r"\b{a}\b")) == 0 { array.clone() } else { format!("{var}_{array}") };
    let (s, e) = span(&sets[0], 0);
    let mut body: Text = [&rest[..s], &rest[e..]].concat();
    body = replace_re(&body, &format!(r"(?<![\w.>]){v}\s*\.\s*{f}\b"), &param);
    body = replace_re(&body, &format!(r"(?<![\w.>]){v}\s*\.\s*{a}\b"), &local);
    // A block-local copy of the flag (`s32 mode = v.flag;`), assigned once: read the parameter instead.
    let mut inlined: Option<Text> = None;
    let copy = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?[ \t]+({ID})\s*=\s*{v}\s*\.\s*{f}\s*;[ \t]*\n"));
    if let Some(c) = copy.search(&rest, 0) {
        let l = st(group(&rest, &c, 1));
        let le = st(&escape(&cs(&l)));
        let line = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?[ \t]+{le}\s*=\s*{p}\s*;[ \t]*\n"));
        let assigned = format!(r"(?<![\w.>]){le}\s*(?:[-+*/|&^%]?=(?!=)|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{le}\b|(?&)\s*{le}\b");
        if let Some(m) = line.search(&body, 0) {
            let (ls, lend) = span(&m, 0);
            let without: Text = [&body[..ls], &body[lend..]].concat();
            if count(&without, &assigned) == 0 && count(&body, &format!(r"\b{le}\b")) >= 2 {
                inlined = Some(replace_re(&without, &format!(r"(?<![\w.>]){le}\b"), &param));
            }
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for size in sizes {
        let declaration = cs(&format!("{indent}{elem} {local}[{size}];\n"));
        let at = hs.min(body.len());
        for b in inlined.iter().chain(std::iter::once(&body)) {
            let at = at.min(b.len());
            let child: Text = [&source[..s0], &b[..at], &declaration, &b[at..], &source[s1..]].concat();
            if child != source && !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_struct_spill_param.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u8 *str, s16 len, u8 draw)\n{\n  struct \n  {\n    u8 chr[15];\n    volatile u8 mode;\n  } text;\n  u8 ch;\n  text.mode = draw;\n  do\n  {\n    ch = str[len];\n    {\n      s32 mode = text.mode;\n      if (mode)\n      {\n        text.chr[0] = ch;\n        text.chr[1] = 0;\n        put(text.chr);\n      }\n    }\n  }\n  while (--len > 0);\n}\n";

    #[test]
    fn folds_the_spill_struct_into_the_parameter_and_a_small_array() {
        let out = variants(&cs(SRC), &cs("f"));
        assert!(!out.is_empty());
        let first: String = out[0].1.iter().collect();
        assert!(first.contains("  u8 chr[2];\n"), "{first}");
        assert!(first.contains("if (draw)"), "{first}");
        assert!(!first.contains("text"), "{first}");
        assert!(!first.contains("mode"), "{first}");
        assert!(first.contains("put(chr);"), "{first}");
        let all: Vec<String> = out.iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| t.contains("u8 chr[15];") && t.contains("s32 mode = draw;")));
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn declines_when_the_flag_is_written_twice_or_not_from_a_parameter() {
        let twice = SRC.replace("  u8 ch;\n", "  u8 ch;\n  text.mode = 1;\n");
        assert!(variants(&cs(&twice), &cs("f")).is_empty());
        let local = SRC.replace("text.mode = draw;", "text.mode = ch;");
        assert!(variants(&cs(&local), &cs("f")).is_empty());
        let taken = SRC.replace("put(text.chr);", "put(&text);");
        assert!(variants(&cs(&taken), &cs("f")).is_empty());
    }
}
