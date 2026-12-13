//! indirect_call_drafts.py: recover m2c's untyped dispatch-table calls from a measured MIPS word load and jalr.
//! `resolve` (symbol -> address) is a Python callable the caller supplies; here a closure (`None`: Python's `None`).
//! A Python exception (an `int()` that cannot be read) is `Err(())`: `ni`.
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close, finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;
const REG: &str = r"\$\w+";
const ARG_SETUP: &str = r"(?:(?:move|addu|addiu|lw|lhu|andi) \$a[0-3], [^\n]+\n){0,2}";

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &str) -> String {
    tx(&escape(&cs(t)))
}
fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn int_or0(t: Option<Text>) -> R<i128> {
    match t {
        Some(x) if !x.is_empty() => int(&x),
        _ => Ok(0),
    }
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn rstrip(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) {
        e -= 1;
    }
    &t[..e]
}
fn reloc() -> String {
    format!(r"(?P<symbol>{IDENT})(?: \+ (?P<offset>{NUMBER}))?")
}
fn tail() -> String {
    format!(r"{ARG_SETUP}jalr (?P=call)\n(?P<delay>[^\n]+)")
}
fn in_place() -> Regex {
    let r = reloc();
    re(&format!(
        r"sll (?P<index>{REG}), (?P<input>{REG}), (?:2|0x2)\nlui (?P<base>{REG}), %hi\((?P<address>{r})\)\naddu (?P=base), (?P=base), (?P=index)\nlw (?P<call>{REG}), %lo\((?P=address)\)\((?P=base)\)\n{}",
        tail()
    ))
}
fn hoisted() -> Regex {
    re(&format!(
        r"sll (?P<index>{REG}), (?P<input>{REG}), (?:2|0x2)\naddu (?P<word>{REG}), (?P=index), (?P<base>\$s[0-7])\nlw (?P<call>{REG}), (?:0|0x0)?\((?P=word)\)\n{}",
        tail()
    ))
}
fn base_re() -> Regex {
    let r = reloc();
    re(&format!(r"lui (?P<base>\$s[0-7]), %hi\((?P<address>{r})\)\naddiu (?P=base), (?P=base), %lo\((?P=address)\)"))
}

/// A regex match over a text with its named groups.
struct Hit<'a> {
    re: Regex,
    text: &'a [char],
    caps: Vec<Option<usize>>,
}
impl<'a> Hit<'a> {
    fn get(&self, name: &str) -> Option<Text> {
        let k = *self.re.names.get(name)?;
        grp(self.text, &self.caps, k).map(|x| x.to_vec())
    }
    fn req(&self, name: &str) -> Text {
        self.get(name).unwrap()
    }
    fn start(&self) -> usize {
        self.caps[0].unwrap()
    }
    fn end(&self) -> usize {
        self.caps[1].unwrap()
    }
    fn start_of(&self, name: &str) -> usize {
        self.caps[2 * self.re.names[name]].unwrap()
    }
}

struct Evidence {
    lines: Text,
    symbol: Text,
    addend: i128,
    start: usize,
    hoisted: bool,
    input: Text,
    delay: Text,
}

fn evidence(asm: &[char]) -> R<Option<Evidence>> {
    let has = |w: &str| asm.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    if asm.is_empty() || !has("jalr") {
        return Ok(None);
    }
    let rows = lines_of(asm).ok_or(())?;
    let kept: Vec<Text> = rows
        .iter()
        .filter(|l| !(l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel "))))
        .map(|l| l.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '))
        .collect();
    let joined: Text = kept.join(&'\n');
    // re.sub(r'(?m)^addu (\$\w+), (\$\w+), \$zero$', r'move \1, \2', lines)
    let sw = re_m(r"^addu (\$\w+), (\$\w+), \$zero$");
    let mut lines: Text = vec![];
    let mut last = 0;
    for m in sw.find_all(&joined) {
        lines.extend_from_slice(&joined[last..m[0].unwrap()]);
        lines.extend("move ".chars());
        lines.extend_from_slice(grp(&joined, &m, 1).unwrap());
        lines.extend(", ".chars());
        lines.extend_from_slice(grp(&joined, &m, 2).unwrap());
        last = m[1].unwrap();
    }
    lines.extend_from_slice(&joined[last..]);
    if re_m(r"^jalr\s").find_all(&lines).len() != 1 {
        return Ok(None);
    }
    let ip = in_place();
    let (dispatch, is_hoisted) = match ip.search(&lines, 0) {
        Some(c) => (Hit { re: ip, text: &lines, caps: c }, false),
        None => {
            let hr = hoisted();
            match hr.search(&lines, 0) {
                Some(c) => (Hit { re: hr, text: &lines, caps: c }, true),
                None => return Ok(None),
            }
        }
    };
    let (symbol, offset);
    if !is_hoisted {
        symbol = dispatch.req("symbol");
        offset = dispatch.get("offset");
    } else {
        let br = base_re();
        let dbase = dispatch.req("base");
        let mut bases = vec![];
        for c in finditer(&br, &lines, 0, dispatch.start()) {
            let h = Hit { re: br.clone(), text: &lines, caps: c };
            if h.req("base") == dbase {
                bases.push(h);
            }
        }
        if bases.len() != 1 {
            return Ok(None);
        }
        let table = &bases[0];
        let before = super::csource::splitlines(&lines[..table.start()]);
        let between = super::csource::splitlines(&lines[table.end()..dispatch.start()]);
        if before.len() > 8 || before.iter().any(|op| op.first().is_some_and(|c| *c == 'b' || *c == 'j')) {
            return Ok(None);
        }
        let mp = re(&format!(r"^(?!b|j|sw |sh |sb |sd |mtc1 )\w+ {}(?:,|$)", esc(&tx(&dbase))));
        if between.iter().any(|op| mp.match_at(op, 0).is_some()) {
            return Ok(None);
        }
        symbol = table.req("symbol");
        offset = table.get("offset");
    }
    let addend = int_or0(offset)?;
    let ev = Evidence {
        symbol,
        addend,
        start: dispatch.start(),
        hoisted: is_hoisted,
        input: dispatch.req("input"),
        delay: dispatch.req("delay"),
        lines: vec![],
    };
    drop(dispatch);
    Ok(Some(Evidence { lines, ..ev }))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(evidence(asm)?.is_some())
}

fn same_address(source: &[char], offset: i128, symbol: &[char], addend: i128, resolve: Resolve) -> bool {
    if source == symbol {
        return offset == addend;
    }
    let Some(f) = resolve else { return false };
    match (f(source), f(symbol)) {
        (Some(b), Some(t)) => b + offset == t + addend,
        _ => false,
    }
}

fn body_tail(part: &View, finish: usize) -> Text {
    let c = &part.clean;
    let r = c[finish.min(c.len())..part.end.min(c.len())].iter().rposition(|&x| x == '}').map(|i| i + finish);
    match r {
        Some(e) => c[finish..e].to_vec(),
        None => {
            let e = c.len().saturating_sub(1);
            if finish < e { c[finish..e].to_vec() } else { vec![] }
        }
    }
}

fn queue_boundary(part: &View, lines: &[char], call_start: usize, indent: &[char], finish: usize) -> R<Option<(usize, String)>> {
    let sp = format!(
        r"addiu \$sp, \$sp, -{NUMBER}\nsw \$s0, {NUMBER}\(\$sp\)\nmove \$s0, \$a0\nsw \$ra, {NUMBER}\(\$sp\)\naddiu \$a0, \$s0, (?P<queue>{NUMBER})\naddiu \$a1, \$sp, (?P<local>{NUMBER})\njal (?P<callee>{IDENT})\naddiu \$a2, \$zero, (?P<flag>{NUMBER})\n"
    );
    let sr = re(&sp);
    let Some(c) = sr.match_at(lines, 0) else { return Ok(None) };
    let start = Hit { re: sr, text: lines, caps: c };
    if re(r"\njalr \$v0\nnop\n(\.L\w+):\nj \1\nnop\n").search(lines, 0).is_none() {
        return Ok(None);
    }
    let prefix = &part.clean[part.opening + 1..call_start];
    let callee = tx(&start.req("callee"));
    let dp = format!(
        r"\s*M2C_UNK (?P<local>{IDENT});\s*{callee}\({IDENT} \+ (?P<queue>{NUMBER}), &(?P=local), (?P<flag>{NUMBER})\);\s*"
    );
    let dr = re(&dp);
    let Some(dc) = full(&dp, prefix) else { return Ok(None) };
    let draft = Hit { re: dr, text: prefix, caps: dc };
    if int(&draft.req("queue"))? != int(&start.req("queue"))? || int(&draft.req("flag"))? != int(&start.req("flag"))? {
        return Ok(None);
    }
    if tx(&draft.req("local")) != format!("sp{:X}", int(&start.req("local"))?) {
        return Ok(None);
    }
    if full(r"\s*(?P<label>\w+):\s*goto (?P=label);\s*", &body_tail(part, finish)).is_none() {
        return Ok(None);
    }
    let needle = cs(&format!("{callee}("));
    let at = prefix.windows(needle.len()).position(|w| w == needle.as_slice()).ok_or(())?;
    Ok(Some((part.opening + 1 + at, format!("do {{ }} while (0);\n{}", tx(indent)))))
}

fn resident_table(part: &View, lines: &[char], call_start: usize, indent: &[char], finish: usize, table: &str) -> R<Vec<Edit>> {
    let qp = format!(
        r"\nsw \$ra, {NUMBER}\(\$sp\)\n(?P<prepare>addiu \$a0, \$s0, (?P<offset>{NUMBER}))\n(?P<label>\.L\w+):\naddiu \$a1, \$sp, {NUMBER}\njal (?P<receive>{IDENT})\n"
    );
    let qr = re(&qp);
    let Some(c) = qr.search(lines, 0) else { return Ok(vec![]) };
    let queue = Hit { re: qr, text: lines, caps: c };
    let needle = format!("\nj {}\n{}\n", tx(&queue.req("label")), tx(&queue.req("prepare")));
    let mut hay: Text = lines.to_vec();
    hay.push('\n');
    let nd = cs(&needle);
    if !hay.windows(nd.len()).any(|w| w == nd.as_slice()) {
        return Ok(vec![]);
    }
    let prefix = &part.clean[part.opening + 1..call_start];
    let ep = format!(
        r"\s*M2C_UNK {IDENT};\s*void \*(?P<queue>{IDENT});\s*(?P<prepare>(?P=queue) = (?P<object>{IDENT}) \+ (?P<offset>{NUMBER});)\s*(?P<label>{IDENT}):\s*{}\((?P=queue), &{IDENT}, {NUMBER}\);\s*",
        tx(&queue.req("receive"))
    );
    let er = re(&ep);
    let Some(ec) = full(&ep, prefix) else { return Ok(vec![]) };
    let entry = Hit { re: er, text: prefix, caps: ec };
    if int(&entry.req("offset"))? != int(&queue.req("offset"))? {
        return Ok(vec![]);
    }
    let repeat = format!(r"\s*{IDENT}\([^;\n]*\);\s*{}\s*goto {};\s*", esc(&tx(&entry.req("prepare"))), tx(&entry.req("label")));
    if full(&repeat, &body_tail(part, finish)).is_none() {
        return Ok(vec![]);
    }
    let begin = part.opening + 1;
    let ind = tx(indent);
    let ps = begin + entry.start_of("prepare");
    Ok(vec![
        (begin, begin, cs(&format!("\n{ind}char *__repair_dispatch_table;"))),
        (ps, ps, cs(&format!("__repair_dispatch_table = {table};\n{ind}do {{ }} while (0);\n{ind}"))),
    ])
}

/// `rewrite(source, name, asm, header='', resolve=None)`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Resolve) -> R<Option<Text>> {
    let fresh = "__repair_dispatch_offset";
    let has = |t: &[char], w: &str| t.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    if !has(source, ")(") {
        return Ok(None);
    }
    let Some(ev) = evidence(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let clean = &part.clean;
    let invoke = re_m(&format!(r"^(?P<indent>[ \t]*)(?:(?P<result>{IDENT}) = )?(?P<call>\*(?:\(s32 \*\))?\()"));
    let field = format!(r"M2C_FIELD\({IDENT}, u16 \*, {NUMBER}\)");
    let index = format!(r"\((?P<index>{field}|{IDENT}) \* (?:4|0x4)\)");
    let pats = [
        format!(r"(?&)(?P<symbol>{IDENT}) \+ {index}"),
        format!(r"(?:\(char \*\))?(?&)(?P<symbol>{IDENT}) \+ (?P<offset>{NUMBER}) \+ {index}"),
        format!(r"{index} \+ \((?:\(char \*\))?&(?P<symbol>{IDENT}) \+ (?P<offset>{NUMBER})\)"),
    ];
    struct M {
        call: Vec<Option<usize>>,
        end: usize,
        finish: usize,
        raw: Text,
        pat: usize,
        caps: Vec<Option<usize>>,
    }
    let mut matches: Vec<M> = vec![];
    let ic = |c: &Vec<Option<usize>>, n: &str| grp(clean, c, invoke.names[n]).map(|x| x.to_vec());
    for call in finditer(&invoke, clean, part.opening + 1, part.end) {
        let Some(end) = close(clean, call[1].unwrap() - 1, '(', ')') else { continue };
        if clean.get(end) != Some(&'(') {
            continue;
        }
        let Some(finish) = close(clean, end, '(', ')') else { continue };
        if clean.get(finish) != Some(&';') {
            continue;
        }
        let raw = clean[call[1].unwrap()..end - 1].to_vec();
        for (k, p) in pats.iter().enumerate() {
            if let Some(c) = full(p, &raw) {
                matches.push(M { call: call.clone(), end, finish: finish + 1, raw: raw.clone(), pat: k, caps: c });
                break;
            }
        }
    }
    if matches.len() != 1 {
        return Ok(None);
    }
    let m = &matches[0];
    let pr = re(&pats[m.pat]);
    let ag = |n: &str| pr.names.get(n).and_then(|&k| grp(&m.raw, &m.caps, k)).map(|x| x.to_vec());
    let offset = int_or0(ag("offset"))?;
    let asym = ag("symbol").unwrap();
    if !same_address(&asym, offset, &ev.symbol, ev.addend, resolve) {
        return Ok(None);
    }
    let (call_start, call_call) = (m.call[0].unwrap(), invoke.names["call"]);
    let result = ic(&m.call, "result");
    let indent = ic(&m.call, "indent").unwrap();
    let mut kind = "void".to_string();
    if let Some(r) = result.as_ref().filter(|r| !r.is_empty()) {
        let dr = re_m(&format!(r"^\s*(s32|u32|void \*)\s*{}\s*;", tx(r)));
        let found = dr.find_all(&clean[..call_start]);
        if found.len() != 1 {
            return Ok(None);
        }
        kind = tx(grp(clean, &found[0], 1).unwrap());
    }
    let idx = tx(&ag("index").unwrap());
    let mut base = format!("(char *)&{}", tx(&asym));
    if offset != 0 {
        base += &format!(" + 0x{offset:X}");
    }
    let mut expression = format!("({idx} * 4)");
    let mut edits: Vec<Edit> = vec![];
    let no_result = result.as_ref().is_none_or(|r| r.is_empty());
    let (end, finish) = (m.end, m.finish);
    let joined: Text = [source, header].concat();
    if no_result && tx(&clean[end..finish]) == "();" {
        if let Some((at, text)) = queue_boundary(&part, &ev.lines, call_start, &indent, finish)? {
            edits.push((at, at, cs(&text)));
        } else if ev.hoisted && !has(&joined, "__repair_dispatch_table") {
            edits = resident_table(&part, &ev.lines, call_start, &indent, finish, &base)?;
            if !edits.is_empty() {
                base = "__repair_dispatch_table".into();
            }
        }
    } else if no_result && !has(&joined, fresh) {
        let fp = format!(r"M2C_FIELD\((?P<base>{IDENT}), u16 \*, (?P<offset>{NUMBER})\)");
        let fr = re(&fp);
        let ic2 = cs(&idx);
        if let Some(fc) = full(&fp, &ic2) {
            let fbase = tx(grp(&ic2, &fc, fr.names["base"]).unwrap());
            let foff = grp(&ic2, &fc, fr.names["offset"]).unwrap().to_vec();
            if tx(&clean[end..finish]) == format!("({fbase});")
                && rstrip(&clean[part.opening + 1..call_start]).ends_with(&cs("do {"))
            {
                if let Some(dc) = full(r"move \$a0, (\$s[0-7])", &ev.delay) {
                    let reg = tx(grp(&ev.delay, &dc, 1).unwrap());
                    let from = ev.start.saturating_sub(80);
                    let rows = super::csource::splitlines(&ev.lines[from..ev.start]);
                    if let Some(prev) = rows.last() {
                        let lp = format!(r"lhu {}, ({NUMBER})?\({}\)", esc(&tx(&ev.input)), esc(&reg));
                        let lr = re(&lp);
                        if let Some(lc) = fullmatch(&[&cs(&lp)], 0, prev) {
                            if int_or0(grp(prev, &lc, 1).map(|x| x.to_vec()))? == int(&foff)? {
                                edits.push((call_start, call_start, cs(&format!("{}u32 {fresh} = {expression};\n", tx(&indent)))));
                                expression = fresh.to_string();
                            }
                            let _ = &lr;
                        }
                    }
                }
            }
        }
    }
    let cs_call = m.call[2 * call_call].unwrap();
    edits.push((cs_call, end, cs(&format!("(*({kind} (**)())({base} + {expression}))"))));
    Ok(Some(edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_drafts.applies" => Some(match applies(&text(a[0])) {
            Ok(v) => b(v),
            Err(()) => "ni".into(),
        }),
        "indirect_call_drafts.rewrite" => {
            let table: Vec<(Text, i128)> = items(a[4])
                .iter()
                .map(|p| {
                    let it = items(p);
                    (text(it[0]), it[1].parse().unwrap())
                })
                .collect();
            let f = move |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let (src, nm, asm, hd) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]));
            let r = if a[5] == "1" { rewrite(&src, &nm, &asm, &hd, Some(&f)) } else { rewrite(&src, &nm, &asm, &hd, None) };
            Some(match r {
                Err(()) => "ni".into(),
                Ok(v) => opt(v, |t| s(&t)),
            })
        }
        _ => None,
    }
}
