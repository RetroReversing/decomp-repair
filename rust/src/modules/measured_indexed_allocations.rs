//! measured_indexed_allocations.py: restore a measured indexed loop over count and allocated-pointer arrays.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, target, candidate)`. `None` (answered `ni`) only where
//! the Python raises or reads what this port does not (a hexadecimal digit `int` accepts that is not ASCII, a size literal
//! `integer` rejects or beyond an `i128`).
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{contains, group, re, re_m};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const FAMILY: &str = "measured_indexed_allocations";

const BODY: &str = "
    u16 @count;
    u32 @index;
    void *@allocated;
    void *@base;
    void *@cursor;
    @base = (char *)&@state + @baseoff;
    @clear(@base, 0, @bytes);
    @index = 0;
    @parse(&@first, &@second);
    @cursor = @base;
    @label: {
        @count = M2C_FIELD(@base, u16 *, @countoff);
        if (@count != 0) {
            @allocated = @alloc(1, @count * @size);
            M2C_FIELD(@cursor, void **, @ptroff) = @allocated;
            @clear(@allocated, 0, M2C_FIELD(@base, u16 *, @countoff) * @size);
        }
        @cursor += 4;
        @index += 1;
        @base += 2;
    }
    if (@index < @limit) goto @label;
    @parse(&@first, &@third);
    M2C_FIELD(&@state, s32 *, @resetoff) = 0;
    @reset();
";

fn words(t: &[char]) -> Text {
    t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}

/// `variants(source, name, header, rows)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let mut sides: Vec<Text> = vec![];
    for side in 0..2 {
        let picked: Vec<Text> = rows.iter().map(|r| if side == 0 { r.1.clone() } else { r.2.clone() }).filter(|t| !t.is_empty()).collect();
        let lines = normalized_integer_lines(&picked)?;
        sides.push(lines.join(&'\n'));
    }
    let (target, candidate) = (&sides[0], &sides[1]);
    if re(r"lhu \$v0, \d+\(\$s0\)\nbeql \$v0, \$zero, \d+\naddiu \$s1, \$s1, 4").search(target, 0).is_none() {
        return none;
    }
    if re(r"lhu \$v0, \d+\(\$s0\)\nbeqz \$v0, \d+").search(candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let inner = &source[(part.opening + 1).min(source.len())..part.end.saturating_sub(1).min(source.len())];
    // Python slices `source[opening+1:end-1]`; an empty or inverted slice has no marks
    let inner = if part.opening + 1 <= part.end.saturating_sub(1) { inner } else { &[][..] };
    if ["/*", "//", "#"].iter().any(|m| contains(inner, m)) {
        return none;
    }
    let sh = shape(BODY, &["baseoff", "bytes", "countoff", "size", "ptroff", "limit", "resetoff"]);
    let Some(m) = sh.match_at(&words(part.body()), 0) else { return none };
    let bodytext = words(part.body());
    let g = |k: &str| -> Text { group(&bodytext, &m, sh.names[k]).to_vec() };
    let e: String = escape(name).iter().collect();
    if re(&format!(r"\bvoid\s+{e}\s*\(\s*void\s*\)\s*$")).search(&part.clean[..part.opening], 0).is_none() {
        return none;
    }
    let names = ["count", "index", "allocated", "base", "cursor", "state", "clear", "parse", "first", "second", "third", "alloc", "reset"];
    let vals: Vec<Text> = names.iter().map(|k| g(k)).collect();
    let mut uniq = vals.clone();
    uniq.sort();
    uniq.dedup();
    if uniq.len() != names.len() {
        return none;
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let mac = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    for c in mac.find_all(&context) {
        if vals.contains(&group(&context, &c, 1).to_vec()) {
            return none;
        }
    }
    let limit = integer(&g("limit"))?;
    let countoff = integer(&g("countoff"))?;
    let ptroff = integer(&g("ptroff"))?;
    let size = integer(&g("size"))?;
    if !(1..=64).contains(&limit) || !(1..=65535).contains(&size) {
        return none;
    }
    let has = |n: String| contains(target, &n);
    if !(has(format!("lhu $v0, {countoff}($s0)"))
        && has(format!("sw $v0, {ptroff}($s1)"))
        && has(format!("sltiu $v0, $s2, {limit}"))
        && has(format!("jal {}", g("alloc").iter().collect::<String>()))
        && has(format!("jal {}", g("clear").iter().collect::<String>())))
    {
        return none;
    }
    let s = |k: &str| -> String { g(k).iter().collect() };
    let (index, base, clear, parse, first) = (s("index"), s("base"), s("clear"), s("parse"), s("first"));
    let (state, alloc, reset) = (s("state"), s("alloc"), s("reset"));
    let (baseoff, bytes, second, third, countoff_s, ptroff_s, limit_s, size_s, resetoff) =
        (s("baseoff"), s("bytes"), s("second"), s("third"), s("countoff"), s("ptroff"), s("limit"), s("size"), s("resetoff"));
    let body = format!(
        "
    u32 {index};
    void *{base};
    {base} = (char *)&{state} + {baseoff};
    {clear}({base}, 0, {bytes});
    {parse}(&{first}, &{second});
    for ({index} = 0; {index} < {limit_s}; {index}++) {{
        if (M2C_FIELD(({base} + {index} * 2), u16 *, {countoff_s}) != 0) {{
            M2C_FIELD(({base} + {index} * 4), void **, {ptroff_s}) =
                {alloc}(1, M2C_FIELD(({base} + {index} * 2), u16 *, {countoff_s}) * {size_s});
            {clear}(M2C_FIELD(({base} + {index} * 4), void **, {ptroff_s}), 0,
                M2C_FIELD(({base} + {index} * 2), u16 *, {countoff_s}) * {size_s});
        }}
    }}
    {parse}(&{first}, &{third});
    M2C_FIELD(&{state}, s32 *, {resetoff}) = 0;
    {reset}();
"
    );
    Some(vec![(FAMILY.to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&body))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_indexed_allocations.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
