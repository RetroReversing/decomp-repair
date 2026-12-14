//! Hold each negated depth in the same signed word until its vertex payload
//! has been written in a triangle or quad run. The cursor still advances once per vertex.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "stage_repeated_vertex_depth_stores";
const TEMP: &str = "nativeVertexZ";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 125,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Vertex {
    start: usize,
    end: usize,
    indent: String,
    newline: &'static str,
    edits: Vec<Edit>,
}

fn text(value: &[char]) -> String {
    value.iter().collect()
}

fn screen_pointer(context: &[char], input: &str, output: &str) -> bool {
    let pointer = |name| {
        re_m(&format!(
            r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{name}[ \t]*;"
        ))
        .find_all(context)
    };
    let in_types = pointer(input);
    let out_types = pointer(output);
    let ([input_type], [output_type]) = (in_types.as_slice(), out_types.as_slice()) else {
        return false;
    };
    let input_type = group(context, input_type, 1);
    if input_type == group(context, output_type, 1) {
        return false;
    }
    re(&format!(
        r"\btypedef\s+struct\s*\{{[^{{}}]*\bs16\s+(?:{IDENT}\s*,\s*)?x\s*,\s*y\s*,\s*z\s*;[^{{}}]*\}}\s*{}\s*;",
        text(input_type)
    ))
    .search(context, 0)
    .is_some()
}

// Reuse is safe when every existing read follows its own capture, within
// a straight-line vertex payload, and the local cannot escape.
fn confined_depth_pairs(part: &View, cursor: &str, decl: &Decl) -> Vec<(usize, usize)> {
    let name = text(decl.name(part));
    if !contains(part.body(), &format!("{name} = (s16) -(s16) (u16)"))
        && !contains(part.body(), &format!("{name} = -(s32) (u16)"))
    {
        return vec![];
    }
    let payload = format!(
        r"[ \t]*(?:do \{{|\}} while \(0\);|{cursor}->(?:[st]|rg|ba) = [^;{{}}\r\n]+;)\r?\n"
    );
    let pair = re_m(&format!(
        concat!(
            r"^[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) ({id})->y;\r?\n",
            r"(?:{payload}){{0,16}}",
            r"[ \t]*({name}) = (?:\(s16\) -\(s16\)|-\(s32\)) \(u16\) \1->z;\r?\n",
            r"(?:{payload}){{0,16}}",
            r"[ \t]*{cursor}->z = (?:({name})|\(s16\) \(({name})\));\r?\n",
            r"(?:{payload}){{0,16}}[ \t]*{cursor}\+\+;\r?\n",
        ),
        name = name,
        cursor = cursor,
        id = IDENT,
        payload = payload,
    ));
    let sites = finditer(&pair, &part.clean, part.opening + 1, part.end);
    let references = refs(part, decl);
    if sites.is_empty()
        || references.len() != sites.len() * 2
        || !references
            .chunks_exact(2)
            .zip(&sites)
            .all(|(pair_refs, hit)| {
                let read = if hit[6].is_some() { 3 } else { 4 };
                pair_refs[0] == span(hit, 2) && pair_refs[1] == span(hit, read)
            })
    {
        return vec![];
    }
    let wrappers = re_m(r"^[ \t]*(do \{|\} while \(0\);)\r?$");
    for hit in &sites {
        let (start, end) = span(hit, 0);
        let region = &part.clean[start..end];
        let mut blocks = 0usize;
        for wrapper in wrappers.find_all(region) {
            if group(region, &wrapper, 1).starts_with(&['d']) {
                blocks += 1;
            } else if blocks > 0 {
                blocks -= 1;
            } else {
                return vec![];
            }
        }
        if blocks != 0 {
            return vec![];
        }
    }
    sites.iter().map(|hit| span(hit, 0)).collect()
}

fn reused_carrier_edits(first: &Vertex, last: &Vertex, carrier: &str) -> Vec<Edit> {
    let (indent, newline) = (&first.indent, first.newline);
    let mut edits = vec![
        (
            first.start,
            first.start,
            cs(&format!("{indent}{{{newline}")),
        ),
        (last.end, last.end, cs(&format!("{indent}}}{newline}"))),
    ];
    edits.extend(first.edits.iter().map(|(start, end, replacement)| {
        (*start, *end, cs(&text(replacement).replace(TEMP, carrier)))
    }));
    edits
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, "->z = (s16) -(s16) (u16)") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    let macro_pattern = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+([A-Za-z_]\w*)");
    let macros = macro_pattern.find_all(&context);
    let macro_named = |identifier: &[char]| {
        macros
            .iter()
            .any(|hit| group(&context, hit, 1) == identifier)
    };
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || macro_named(&cs(TEMP))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter()
            .any(|(name, bits, signed)| {
                scalar(&cs(name), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }

    let locals = locals_for(&part);
    let carrier = cs(TEMP);
    let mut proposals = Vec::new();
    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        let tex = format!(r"[ \t]*{cursor}->[st] = (?:\(s16\) )?{IDENT};\r?\n");
        let color = format!(
            concat!(
                r"[ \t]*\{{[ \t]*\r?\n[ \t]*s32 {id} = [A-Za-z0-9_.() <>+&-]+;\r?\n",
                r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n[ \t]*\}}[ \t]*\r?\n",
            ),
            id = IDENT,
            cursor = cursor
        );
        let pattern = re_m(&format!(
            concat!(
                r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \2->y;\r?\n",
                r"((?:{tex}){{0,2}})",
                r"([ \t]*{cursor}->z = \(s16\) -\(s16\) \(u16\) \2->z;\r?\n)",
                r"((?:{tex}){{0,2}})((?:{color}){{2}})",
                r"([ \t]*{cursor}\+\+;\r?\n)",
            ),
            id = IDENT,
            cursor = cursor,
            tex = tex,
            color = color
        ));
        let tex_line = re_m(&format!(
            r"^[ \t]*{cursor}->([st]) = (?:\(s16\) )?({IDENT});\r?\n"
        ));
        let name_use = re(&format!(r"\b({IDENT})\b"));
        let calls = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
        let cast = re(r"\((?:s16|u16|s32|u32)\)");
        let mut sites: Vec<Vertex> = Vec::new();
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let input = text(group(clean, &hit, 2));
            let colors = group(clean, &hit, 6);
            let color_text = text(colors);
            let non_casts = cast
                .find_all(colors)
                .iter()
                .map(|hit| {
                    let (lo, hi) = span(hit, 0);
                    (lo, hi, vec![' '; hi - lo])
                })
                .collect::<Vec<_>>();
            let without_casts = edit(colors, &non_casts);
            let tex_lines = [group(clean, &hit, 3), group(clean, &hit, 5)].concat();
            let texture = tex_line.find_all(&tex_lines);
            if source[start..end] != clean[start..end]
                || !screen_pointer(&context, &input, &cursor)
                || re_m(&format!(
                    r"^[ \t]*[^;{{}}\r\n]*\bvolatile\b[^;{{}}\r\n]*\b{input}\b"
                ))
                .search(&context, 0)
                .is_some()
                || re_m(&format!(
                    r"^[ \t]*(?:{IDENT}[ \t]+)+\**\s*{input}[ \t]*[=;\[,]"
                ))
                .search(part.body(), 0)
                .is_some()
                || calls.search(&without_casts, 0).is_some()
                || color_text.contains("++")
                || color_text.contains("--")
                || color_text.matches(&format!("{cursor}->rg")).count() != 1
                || color_text.matches(&format!("{cursor}->ba")).count() != 1
                || name_use.find_all(&clean[start..end]).iter().any(|token| {
                    let id = group(&clean[start..end], token, 1);
                    id == carrier.as_slice() || macro_named(id)
                })
                || texture.len() != 2
                || group(&tex_lines, &texture[0], 1) == group(&tex_lines, &texture[1], 1)
                || texture.iter().any(|site| {
                    let id = group(&tex_lines, site, 2);
                    !locals.iter().any(|decl| {
                        decl.start < start
                            && decl.name(&part) == id
                            && matches!(
                                text(decl.type_(&part)).as_str(),
                                "s16" | "u16" | "s32" | "u32"
                            )
                            && super::c_scan::enclosing_block(
                                clean,
                                decl.start as isize,
                                part.opening as isize,
                            )
                            .and_then(|block| {
                                super::pattern_repairs::close(clean, block as usize, '{', '}')
                            })
                            .is_some_and(|end| end > start)
                    })
                })
            {
                continue;
            }
            let indent = text(group(clean, &hit, 1));
            let newline = if source[end - 2] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let capture = span(&hit, 3).0;
            let (old_store, old_store_end) = span(&hit, 4);
            let advance = span(&hit, 7).0;
            sites.push(Vertex {
                start,
                end,
                indent: indent.clone(),
                newline,
                edits: vec![
                    (
                        capture,
                        capture,
                        cs(&format!(
                            "{indent}{TEMP} = -(s32) (u16) {input}->z;{newline}"
                        )),
                    ),
                    (old_store, old_store_end, vec![]),
                    (
                        advance,
                        advance,
                        cs(&format!("{indent}{cursor}->z = (s16) ({TEMP});{newline}")),
                    ),
                ],
            });
        }
        let may_reuse = !re_m(r"^[ \t]*#|\b(?:setjmp|_setjmp|sigsetjmp|__builtin_setjmp)\b")
            .search(part.body(), 0)
            .is_some();
        let reusable: Vec<_> = locals
            .iter()
            .filter(|decl| {
                may_reuse
                    && matches!(text(decl.type_(&part)).as_str(), "s16" | "s32")
                    && !macro_named(decl.name(&part))
                    && super::c_scan::enclosing_block(
                        clean,
                        decl.start as isize,
                        part.opening as isize,
                    ) == Some(part.opening as isize)
            })
            .filter_map(|decl| {
                let pairs = confined_depth_pairs(&part, &cursor, decl);
                (!pairs.is_empty()).then_some((decl, pairs))
            })
            .collect();
        let mut reuse = Vec::new();
        let mut groups: BTreeMap<usize, Vec<Vec<Edit>>> = BTreeMap::new();
        for run in sites.chunk_by(|a, b| a.end == b.start) {
            let (first, last) = match run {
                [first, _, last] | [first, _, _, last] => (first, last),
                _ => continue,
            };
            let (indent, newline) = (&first.indent, first.newline);
            let mut edits = vec![
                (
                    first.start,
                    first.start,
                    cs(&format!("{indent}{{{newline}{indent}s32 {TEMP};{newline}")),
                ),
                (last.end, last.end, cs(&format!("{indent}}}{newline}"))),
            ];
            edits.extend(run.iter().flat_map(|vertex| vertex.edits.iter().cloned()));
            groups.entry(run.len()).or_default().push(edits);
            for (decl, pairs) in &reusable {
                if decl.end < first.start
                    && pairs
                        .iter()
                        .all(|&(lo, hi)| hi <= first.start || lo >= last.end)
                {
                    reuse.push(reused_carrier_edits(first, last, &text(decl.name(&part))));
                }
            }
        }
        for runs in groups.into_values() {
            if runs.len() > 1 {
                let together: Vec<_> = runs.iter().flatten().cloned().collect();
                proposals.push((cs(FAMILY), edit(source, &together)));
            }
            proposals.extend(
                runs.into_iter()
                    .take(8)
                    .map(|edits| (cs(FAMILY), edit(source, &edits))),
            );
        }
        proposals.extend(
            reuse
                .into_iter()
                .take(8)
                .map(|edits| (cs(FAMILY), edit(source, &edits))),
        );
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "stage_repeated_vertex_depth_stores.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(function), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"
typedef short s16;
typedef unsigned short u16;
typedef int s32;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
typedef struct { s16 pad, x, y, z; s32 clip; } Screen;
extern Vertex *out;
extern Screen *screen;
"#;

    const VERTEX: &str = r#"*(s16 *)out = (u16) (u16) screen->x;
out->y = (s16) -(s16) (u16) screen->y;
out->z = (s16) -(s16) (u16) screen->z;
out->s = (s16) coordS;
out->t = (s16) coordT;
{
s32 packed = high << 8;
out->rg = (s16) (packed + low);
}
{
s32 packed = blue << 8;
out->ba = (s16) (packed + alpha);
}
out++;
"#;

    fn fixture() -> String {
        format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns32 high, low, blue, alpha;\n{}",
            VERTEX.repeat(4)
        ) + "}\n"
    }

    #[test]
    fn stages_all_four_reads_and_keeps_every_cursor_advance() {
        let src = fixture();
        let candidate = src.replace("*(s16 *)out", "{\ns32 nativeVertexZ;\n*(s16 *)out");
        let declaration = "{\ns32 nativeVertexZ;\n";
        let (start, end) = candidate.split_once(declaration).unwrap();
        let expected = format!(
            "{start}{declaration}{}",
            end.replace(declaration, "")
                .replace(
                    "out->z = (s16) -(s16) (u16) screen->z;",
                    "nativeVertexZ = -(s32) (u16) screen->z;"
                )
                .replace("out++;", "out->z = (s16) (nativeVertexZ);\nout++;")
                .replace("out++;\n}\n", "out++;\n}\n}\n")
        );
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn stages_a_triangle_with_an_earlier_separately_scoped_carrier() {
        let prefix = "void f(void) {\ns16 coordS;\ns16 coordT;\ns32 high, low, blue, alpha;\n{\ns32 nativeVertexZ;\nuse_depth(nativeVertexZ);\n}\n";
        let src = format!("{prefix}{}{close}", VERTEX.repeat(3), close = "}\n");
        let vertex = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "nativeVertexZ = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (nativeVertexZ);\nout++;");
        let expected = format!(
            "{prefix}{{\ns32 nativeVertexZ;\n{}{close}",
            vertex.repeat(3),
            close = "}\n}\n"
        );
        assert_eq!(
            variants(&cs(&src), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );

        let reads_existing = src.replace("packed + alpha", "packed + nativeVertexZ");
        assert!(variants(&cs(&reads_existing), &cs("f"), &cs(HEADER)).is_empty());
    }

    const STAGED: &str = r#"out->y = (s16) -(s16) (u16) screen->y;
depth = (s16) -(s16) (u16) screen->z;
do {
out->s = (s16) coordS;
out->z = depth;
} while (0);
out->t = (s16) coordT;
out++;
"#;

    fn reuse_fixture(staged: &str) -> String {
        format!(
            "void f(void) {{\ns16 coordS;\ns16 coordT;\ns16 depth;\ns32 high, low, blue, alpha;\n{}observe(out);\n{staged}}}\n",
            VERTEX.repeat(3)
        )
    }

    #[test]
    fn reuses_an_existing_depth_carrier_for_the_first_vertex_only() {
        let source = reuse_fixture(STAGED);
        let staged_first = VERTEX
            .replace(
                "out->z = (s16) -(s16) (u16) screen->z;",
                "depth = -(s32) (u16) screen->z;",
            )
            .replace("out++;", "out->z = (s16) (depth);\nout++;");
        let expected = source.replace(
            &VERTEX.repeat(3),
            &format!("{{\n{staged_first}{}}}\n", VERTEX.repeat(2)),
        );
        let proposals = variants(&cs(&source), &cs("f"), &cs(HEADER));
        assert_eq!(proposals.len(), 2);
        assert_eq!(proposals[1], (cs(FAMILY), cs(&expected)));
    }

    #[test]
    fn skips_carriers_with_an_escape_or_a_nonlocal_read() {
        let source = reuse_fixture(STAGED);
        for invalid in [
            source.replace("s16 depth;", "volatile s16 depth;"),
            source.replace("observe(out);", "observe(&depth);"),
            source.replace("observe(out);", "observe(depth);"),
            source.replace("} while (0);", "} while (again);"),
            source
                .replace("do {", "if (visible) {")
                .replace("} while (0);", "}"),
        ] {
            let proposals = variants(&cs(&invalid), &cs("f"), &cs(HEADER));
            assert_eq!(proposals.len(), 1);
            assert!(!text(&proposals[0].1).contains("depth = -(s32)"));
        }
    }

    #[test]
    fn leaves_observable_or_noncontiguous_writes_alone() {
        let src = fixture();
        for invalid in [
            src.replace("packed + alpha", "packed + read_alpha()"),
            src.replace("packed + alpha", "packed + (read_alpha)()"),
            src.replace("out++;", "out++;\nobserve(out);"),
            src.replace("out->t = (s16) coordT;", "out->s = (s16) coordT;"),
            src.replace("out->ba = ", "out->rg = "),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
        let header = HEADER.replace("extern Screen *screen;", "extern volatile Screen *screen;");
        assert!(variants(&cs(&src), &cs("f"), &cs(&header)).is_empty());
    }
}
