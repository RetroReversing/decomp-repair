//! measured_kmc_record_reads.py: recover measured KMC record reads and the calls that consume their values.
//! `variants(source, name, header, rows, resolve=None)`: `rows` are `(tag, left, right)`; `resolve` is Python's callable
//! symbol -> address, here an `Option<&dyn Fn>` (the generator's `WRAPPERS` entry passes a dict's `.get`). `None` result:
//! Python raises or reads a number this port does not (non-ASCII digits, beyond an `i128`): keep the Python.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, re, re_m, Edit};
use super::wave3_m_util::{finditer, fullmatch, grp};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Row = (Text, Text, Text);
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;
type Ni = ();

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}
fn s_of(x: &[char]) -> String {
    x.iter().collect()
}
fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// A match with its pattern, to read named groups.
struct M<'a> {
    re: Regex,
    c: Caps,
    t: &'a [char],
}
impl<'a> M<'a> {
    fn g(&self, n: &str) -> &'a [char] {
        grp(self.t, &self.c, self.re.names[n]).unwrap()
    }
    fn start(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n]].unwrap()
    }
    fn end(&self, n: &str) -> usize {
        self.c[2 * self.re.names[n] + 1].unwrap()
    }
    fn s(&self) -> usize {
        self.c[0].unwrap()
    }
    fn e(&self) -> usize {
        self.c[1].unwrap()
    }
}
fn search<'a>(r: &Regex, text: &'a [char]) -> Option<M<'a>> {
    r.search(text, 0).map(|c| M { re: r.clone(), c, t: text })
}
fn all<'a>(r: &Regex, text: &'a [char]) -> Vec<M<'a>> {
    finditer(r, text, 0, text.len()).into_iter().map(|c| M { re: r.clone(), c, t: text }).collect()
}

/// `int(text)` for ASCII digits.
fn pyint(x: &[char]) -> Result<i128, Ni> {
    if x.is_empty() || !x.iter().all(|c| c.is_ascii_digit()) {
        return Err(());
    }
    s_of(x).parse::<i128>().map_err(|_| ())
}
fn int(x: &[char]) -> Result<i128, Ni> {
    integer(x).ok_or(())
}

fn snapshot_re() -> Regex {
    re(&format!(
        r"lw \$a0, (?P<flags>\d+)\(\$v0\)\nlui \$v1, %hi\((?P<callback>{IDENT})\)\naddiu \$v1, \$v1, %lo\((?P=callback)\)\nlui \$at, %hi\((?P<shared>{IDENT})\)\nsw \$v0, %lo\((?P=shared)\)\(\$at\)\nsw \$v1, (?P<hook>\d+)\(\$v0\)\nori \$a0, \$a0, (?P<mask>\d+)\nsw \$a0, (?P=flags)\(\$v0\)"
    ))
}
fn snapshot_source_re() -> Regex {
    re(&format!(
        r"(?P<publish>M2C_FIELD\(&(?P<owner>{IDENT}), void \*\*, (?P<shared>{NUMBER})\) = (?P<obj>{IDENT});)\s*M2C_FIELD\((?P=obj), M2C_UNK \*\*, (?P<hook>{NUMBER})\) = &(?P<callback>{IDENT});\s*M2C_FIELD\((?P=obj), s32 \*, (?P<flags>{NUMBER})\) = \(s32\) \((?P<read>M2C_FIELD\((?P=obj), s32 \*, (?P=flags)\)) \| (?P<mask>{NUMBER})\);"
    ))
}
fn table_re() -> Regex {
    re(&format!(
        r"lui \$v1, %hi\((?P<index>{IDENT})\)\nlbu \$v1, %lo\((?P=index)\)\(\$v1\)\n(?:addiu \$sp, \$sp, -\d+\nsw \$ra, \d+\(\$sp\)\n)?sll \$v0, \$v1, (?P<lead>\d+)\naddu \$v0, \$v0, \$v1\nsll \$v0, \$v0, (?P<tail>\d+)\nlui \$a1, %hi\((?P<table>{IDENT})\)\naddu \$a1, \$a1, \$v0\nlhu \$a1, %lo\((?P=table)\)\(\$a1\)\njal (?P<call>{IDENT})\naddiu \$a0, \$zero, (?P<argument>\d+)"
    ))
}
fn table_source_re() -> Regex {
    re(&format!(
        r"\b(?P<call>{IDENT})\((?P<argument>{NUMBER}), \*\(&(?P<obj>{IDENT}) \+ (?P<table>{NUMBER}) \+ \(M2C_FIELD\(&(?P=obj), u8 \*, (?P<index>{NUMBER})\) \* (?P<stride>{NUMBER})\)\)\);"
    ))
}
fn pass_re() -> Regex {
    re(&format!(
        r"sltu \$a2, \$zero, \$v0\nsrl \$v0, \$a0, 8\nandi \$v0, \$v0, 3\nbne \$v0, \$v1, \d+\nmove \$a1, \$a2\nandi \$v0, \$a0, 15\nxor \$v0, \$v0, \$a3\nsltu \$v0, \$zero, \$v0\nnegu \$v0, \$v0\nand \$a1, \$a2, \$v0\nandi \$v0, \$a1, 255\nbnez \$v0, \d+\nnop\nlui \$at, %hi\((?P<field>{IDENT})\)\nsb \$zero, %lo\((?P=field)\)\(\$at\)\njal (?P<call>{IDENT})\nnop\njal (?P<next>{IDENT})\nnop"
    ))
}
fn pass_source_re() -> Regex {
    re(&format!(
        r"if \(!\((?P<value>{IDENT}) & 0xFF\)\) \{{\s*M2C_FIELD\(&(?P<owner>{IDENT}), s8 \*, (?P<field>{NUMBER})\) = 0;\s*(?P<call>{IDENT})\((?P<args>M2C_FIELD\(&{IDENT}, u32 \*, {NUMBER}\), (?P=value), {IDENT}, {IDENT})\);\s*(?P<next>{IDENT})\(\);\s*\}}"
    ))
}
fn arm_source_re() -> Regex {
    re(&format!(
        r"if \((?P<bits>{IDENT}) & (?P<mask>{NUMBER})\) \{{\s*(?P<out>{IDENT}) \|= M2C_FIELD\(\((?P<global>{IDENT}) \+ \((?P<index>{IDENT}|\({IDENT} & 0xFF\)) \* (?P<stride>{NUMBER})\)\), s32 \*, (?P<field>{NUMBER})\);\s*\}}"
    ))
}

enum Evidence<'a> {
    Snapshot(M<'a>),
    Tables(Vec<M<'a>>),
    Pass(M<'a>),
    Arm(Vec<i128>),
}

fn row_eq(r: &Row, a: &str, b: &[char], c: &[char]) -> bool {
    r.0 == cs(a) && r.1 == b && r.2 == c
}

/// `variants(source, name, header, rows, resolve=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Option<Vec<(Text, Text)>> {
    run(source, name, header, rows, resolve).ok()
}

fn run(source: &[char], name: &[char], header: &[char], rows: &[Row], resolve: Resolve) -> Result<Vec<(Text, Text)>, Ni> {
    if !(29..=196).contains(&rows.len()) {
        return Ok(vec![]);
    }
    let changed: Vec<&Row> = rows.iter().filter(|r| r.0 != [' ']).collect();
    if ![8, 10, 12, 26].contains(&changed.len()) {
        return Ok(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts).ok_or(())?.join(&'\n');
    let family;
    let mut evidence: Option<Evidence> = None;
    let found;
    if resolve.is_some() && changed.len() == 10 && {
        found = search(&snapshot_re(), &target);
        found.as_ref().is_some_and(|w| {
            let at = t(&[&cs("lui $at, %hi("), w.g("shared"), &cs(")")]);
            changed.iter().any(|r| row_eq(r, "o", &[], &at)) && changed.iter().any(|r| row_eq(r, "o", &at, &[]))
        })
    } {
        family = "measured_pre_publish_field_read";
        evidence = Some(Evidence::Snapshot(found.unwrap()));
    } else if resolve.is_some() && changed.len() == 12 && {
        let tables = all(&table_re(), &target);
        if tables.len() == 4 && scaled_table_changes(&changed, &tables)? {
            evidence = Some(Evidence::Tables(tables));
            true
        } else {
            false
        }
    } {
        family = "measured_byte_stride_halfword_calls";
    } else if resolve.is_some() && changed.len() == 8 && {
        let w = search(&pass_re(), &target);
        match w {
            Some(w) if changed.iter().any(|r| r.1.is_empty() && r.2 == cs("move $a2, $t0")) => {
                evidence = Some(Evidence::Pass(w));
                true
            }
            _ => false,
        }
    } {
        family = "measured_drop_inferred_guarded_call_args";
    } else if changed.len() == 26 && {
        match arm_fields(&changed)? {
            Some(f) if !f.is_empty() => {
                evidence = Some(Evidence::Arm(f));
                true
            }
            _ => false,
        }
    } {
        family = "measured_guarded_record_bases";
    } else {
        return Ok(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(vec![]) };
    part.end = end;
    let fixed = match evidence.unwrap() {
        Evidence::Snapshot(w) => snapshot_build(&part, header, resolve, &w)?,
        Evidence::Tables(ts) => typed_tables(&part, header, resolve, &ts)?,
        Evidence::Pass(w) => drop_args(&part, name, header, resolve, &w)?,
        Evidence::Arm(f) => arm_bases(&part, header, &f)?,
    };
    Ok(match fixed {
        Some(f) if !f.is_empty() => vec![(cs(family), f)],
        _ => vec![],
    })
}

fn snapshot_build(part: &View, header: &[char], resolve: Resolve, target: &M) -> Result<Option<Text>, Ni> {
    let local = cs("__repair_pre_publish_flags");
    let Some(m) = search(&snapshot_source_re(), part.body()) else { return Ok(None) };
    if contains(&part.source, &local) || contains(header, &local) || m.g("callback") != target.g("callback") {
        return Ok(None);
    }
    let resolve = resolve.unwrap();
    let Some(owner) = resolve(m.g("owner")) else { return Ok(None) };
    if Some(owner + int(m.g("shared"))?) != resolve(target.g("shared")) {
        return Ok(None);
    }
    for key in ["flags", "hook", "mask"] {
        if int(m.g(key))? != pyint(target.g(key))? {
            return Ok(None);
        }
    }
    let start = part.opening + 1;
    let edits: Vec<Edit> = vec![
        (start, start, t(&[&cs("\n    s32 "), &local, &cs(";")])),
        (start + m.s(), start + m.s(), t(&[&local, &cs(" = "), m.g("read"), &cs(";\n    ")])),
        (start + m.start("read"), start + m.end("read"), local.clone()),
    ];
    Ok(Some(edit(&part.source, &edits)))
}

fn scaled_table_changes(changed: &[&Row], tables: &[M]) -> Result<bool, Ni> {
    for (i, inst) in tables.iter().enumerate() {
        let (shift, upper, lower) = (changed[3 * i], changed[3 * i + 1], changed[3 * i + 2]);
        let old = fullmatch(&[&cs(&format!(r"lui \$a1, %hi\(({IDENT})\)"))], 0, &upper.2);
        let tail = pyint(inst.g("tail"))?;
        let Some(old) = old else { return Ok(false) };
        let norm = normalized_integer_lines(&[shift.1.clone(), shift.2.clone()]).ok_or(())?;
        let want = [cs(&format!("sll $v0, $v0, {tail}")), cs(&format!("sll $v0, $v0, {}", tail + 2))];
        let oldname = grp(&upper.2, &old, 1).unwrap();
        if norm != want
            || upper.1 != t(&[&cs("lui $a1, %hi("), inst.g("table"), &cs(")")])
            || lower.1 != t(&[&cs("lhu $a1, %lo("), inst.g("table"), &cs(")($a1)")])
            || lower.2 != t(&[&cs("lhu $a1, %lo("), oldname, &cs(")($a1)")])
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn typed_tables(part: &View, header: &[char], resolve: Resolve, targets: &[M]) -> Result<Option<Text>, Ni> {
    let resolve = resolve.unwrap();
    let first = &targets[0];
    let (start_symbol, table_symbol) = (first.g("index"), first.g("table"));
    let (Some(start), Some(table)) = (resolve(start_symbol), resolve(table_symbol)) else { return Ok(None) };
    if start == table {
        return Ok(None);
    }
    let mut hay = part.clean.clone();
    hay.extend(blank(header));
    for symbol in [start_symbol, table_symbol] {
        if re(&format!(r"\b{}\b", s_of(symbol))).search(&hay, 0).is_some() {
            return Ok(None);
        }
    }
    let lookups = all(&table_source_re(), part.body());
    if lookups.len() != targets.len() {
        return Ok(None);
    }
    let mut edits: Vec<Edit> = vec![];
    let body_start = part.opening + 1;
    for (hit, inst) in lookups.iter().zip(targets) {
        let addr = resolve(hit.g("obj"));
        let (lead, tail) = (pyint(inst.g("lead"))?, pyint(inst.g("tail"))?);
        let index = resolve(inst.g("index"));
        let (Some(addr), Some(index)) = (addr, index) else { return Ok(None) };
        if index != addr + int(hit.g("index"))? || !(0..8).contains(&lead) || !(0..8).contains(&tail) {
            return Ok(None);
        }
        if addr + int(hit.g("table"))? != table
            || inst.g("table") != table_symbol
            || inst.g("call") != hit.g("call")
            || int(hit.g("argument"))? != pyint(inst.g("argument"))?
            || int(hit.g("stride"))? != (((1i128 << lead) + 1) << tail)
        {
            return Ok(None);
        }
        let fixed = t(&[
            hit.g("call"), &cs("("), hit.g("argument"), &cs(", M2C_FIELD("), table_symbol, &cs(", u16 *, "), start_symbol,
            &cs(&format!("[{}] * ", index - start)), hit.g("stride"), &cs("));"),
        ]);
        edits.push((body_start + hit.s(), body_start + hit.e(), fixed));
    }
    let wanted: Vec<Option<i128>> = (0..targets.len() as i128).map(|k| Some(start + k)).collect();
    let got: Vec<Option<i128>> = targets.iter().map(|i| resolve(i.g("index"))).collect();
    if got != wanted {
        return Ok(None);
    }
    let declaration = part.source[..part.opening.min(part.source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    if re(r"void\s+").match_at(sl(&part.clean, declaration, part.opening), 0).is_none() {
        return Ok(None);
    }
    edits.push((
        declaration,
        declaration,
        t(&[&cs("extern u8 "), start_symbol, &cs("[];\nextern u8 "), table_symbol, &cs("[];\n\n")]),
    ));
    Ok(Some(edit(&part.source, &edits)))
}

fn drop_args(part: &View, name: &[char], header: &[char], resolve: Resolve, target: &M) -> Result<Option<Text>, Ni> {
    let resolve = resolve.unwrap();
    let Some(hit) = search(&pass_source_re(), part.body()) else { return Ok(None) };
    let callee = target.g("call");
    if hit.g("call") != callee || hit.g("next") != target.g("next") || callee == name {
        return Ok(None);
    }
    let Some(addr) = resolve(hit.g("owner")) else { return Ok(None) };
    if Some(addr + int(hit.g("field"))?) != resolve(target.g("field")) {
        return Ok(None);
    }
    let c = s_of(callee);
    let decl = search(
        &re_m(&format!(r"^[ \t]*(?:M2C_UNK|s32|void)\s+{c}\((?P<args>u32, s32, s32, s8)\);")),
        sl(&part.clean, 0, part.opening),
    );
    let word = re(&format!(r"\b{c}\b"));
    let Some(decl) = decl else { return Ok(None) };
    if word.find_all(&part.clean).len() != 2 || word.search(&blank(header), 0).is_some() {
        return Ok(None);
    }
    let start = part.opening + 1;
    let edits: Vec<Edit> =
        vec![(decl.start("args"), decl.end("args"), cs("void")), (start + hit.start("args"), start + hit.end("args"), vec![])];
    Ok(Some(edit(&part.source, &edits)))
}

fn arm_fields(changed: &[&Row]) -> Result<Option<Vec<i128>>, Ni> {
    let mut target = vec![];
    let load_re = re(r"lw \$v0, (\d+)\(\$(v0|a0)\)");
    for k in 0..changed.len() / 2 {
        let (add, load) = (changed[2 * k], changed[2 * k + 1]);
        let norm = normalized_integer_lines(&[load.1.clone(), load.2.clone()]).ok_or(())?;
        let (left, right) = (&norm[0], &norm[1]);
        let Some(hit) = fullmatch(&[&cs(r"lw \$v0, (\d+)\(\$(v0|a0)\)")], 0, left) else { return Ok(None) };
        let _ = &load_re;
        let field = grp(left, &hit, 1).unwrap();
        let reg = grp(left, &hit, 2).unwrap();
        let (old, expected) = if reg == ['v', '0'] {
            ("v1", ("addu $v0, $v0, $v1", "addu $v1, $v1, $v0"))
        } else {
            ("v0", ("addu $a0, $a0, $v0", "addu $v0, $v0, $a0"))
        };
        if add.1 != cs(expected.0) || add.2 != cs(expected.1) || *right != t(&[&cs("lw $v0, "), field, &cs(&format!("($"))[..], &cs(old), &cs(")")]) {
            return Ok(None);
        }
        target.push(pyint(field)?);
    }
    Ok(Some(target))
}

fn arm_bases(part: &View, header: &[char], fields: &[i128]) -> Result<Option<Text>, Ni> {
    let local = cs("__repair_arm_base");
    let arms = all(&arm_source_re(), part.body());
    if contains(&part.source, &local) || contains(header, &local) || arms.len() != fields.len() {
        return Ok(None);
    }
    let first = &arms[0];
    let (base, bits, output) = (first.g("global"), first.g("bits"), first.g("out"));
    let (b, bt, o) = (s_of(base), s_of(bits), s_of(output));
    if re(&format!(r"\bextern s32 {b};")).search(sl(&part.clean, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    for (arm, &field) in arms.iter().zip(fields) {
        if arm.g("global") != base || arm.g("bits") != bits || arm.g("out") != output {
            return Ok(None);
        }
        if int(arm.g("field"))? != field || int(arm.g("stride"))? != 56 {
            return Ok(None);
        }
    }
    let head = search(
        &re(&format!(
            r"if \({bt} & 1\) \{{\s*(?P<old>{IDENT}) = \(char \*\)\(\({b} \+ \((?P<index>{IDENT}) \* (?P<stride>{NUMBER})\)\)\);\s*{o} = M2C_FIELD\((?P=old), s32 \*, (?P<field>{NUMBER})\);\s*\}}"
        )),
        part.body(),
    );
    let Some(head) = head else { return Ok(None) };
    if int(head.g("stride"))? != 56 {
        return Ok(None);
    }
    let old = s_of(head.g("old"));
    if re(&format!(r"\b{old}\b")).find_all(part.body()).len() != 3 {
        return Ok(None);
    }
    let decl = re(&format!(r"\bchar \*{old};")).search(sl(part.body(), 0, head.s()), 0);
    let Some(decl) = decl else { return Ok(None) };
    if head.e() > first.s() {
        return Ok(None);
    }
    let start = part.opening + 1;
    let mut changes: Vec<Edit> = vec![(start + decl[0].unwrap(), start + decl[1].unwrap(), vec![])];
    let all_hits: Vec<(&M, bool)> = std::iter::once((&head, true)).chain(arms.iter().map(|a| (a, false))).collect();
    for (hit, is_head) in all_hits {
        let (mask, op): (&[char], &str) = if is_head { (&['1'], "=") } else { (hit.g("mask"), "|=") };
        let text = t(&[
            &cs("if ("), bits, &cs(" & "), mask, &cs(") {\n        s32 "), &local, &cs(" = "), base, &cs(";\n        "), &local,
            &cs(" += "), hit.g("index"), &cs(" * "), hit.g("stride"), &cs(";\n        "), output, &cs(" "), &cs(op),
            &cs(" M2C_FIELD("), &local, &cs(", s32 *, "), hit.g("field"), &cs(");\n    }"),
        ]);
        changes.push((start + hit.s(), start + hit.e(), text));
    }
    Ok(Some(edit(&part.source, &changes)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let _ = escape(&[]);
    match name {
        "measured_kmc_record_reads.variants" => {
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
