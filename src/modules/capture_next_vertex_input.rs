//! Load the following screen pointer while the current vertex writes its
//! color payload. Keep the vertex cursor's original publication point.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::stage_repeated_vertex_depth_stores::ordinary_screen_pointer_type;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "capture_next_vertex_input";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct Vertex {
    start: usize,
    end: usize,
    input: String,
    input_type: String,
    uses: [(usize, usize); 3],
    after_texture: usize,
    indent: String,
    newline: &'static str,
}

pub(super) fn local_depth(part: &View, start: usize, name: &[char]) -> bool {
    let clean = &part.clean;
    let enclosing = |at| super::c_scan::enclosing_block(clean, at as isize, part.opening as isize);
    let Some(block) = enclosing(start).filter(|&block| block >= 0) else {
        return false;
    };
    let block = block as usize;
    let Some(end) = super::pattern_repairs::close(clean, block, '{', '}') else {
        return false;
    };
    let name_text: String = name.iter().collect();
    let declaration = re_m(&format!(r"^[ \t]*s32[ \t]+{name_text};"));
    !address_taken(&clean[block..end], name)
        && finditer(&declaration, clean, block + 1, start)
            .iter()
            .any(|hit| enclosing(span(hit, 0).0) == Some(block as isize))
}

pub fn variants(
    source: &[char],
    function: &[char],
    header: &[char],
) -> Vec<(Vec<char>, Vec<char>)> {
    if !contains(source, " = -(s32) (u16)") {
        return vec![];
    }
    let Some(part) = view(source, function) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header, &cs("\n"), &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+([A-Za-z_]\w*)").find_all(&context);
    let macro_named = |name: &[char]| macros.iter().any(|hit| group(&context, hit, 1) == name);
    let identifier = re(&format!(r"\b({IDENT})\b"));
    let calls = re(&format!(r"\b{IDENT}[ \t]*\(|\)[ \t]*\("));
    let cast = re(r"\((?:s16|u16|s32|u32)\)");
    let local: String = fresh(source, &context, &cs("nextScreenVertex"))
        .into_iter()
        .collect();
    let mut proposals = Vec::new();

    for cursor in texture_cursors(source, clean, &header, part.opening, part.end) {
        let tex = format!(r"[ \t]*{cursor}->[st] = (?:\(s16\) )?{IDENT};\r?\n");
        let color = format!(
            concat!(
                r"[ \t]*\{{[ \t]*\r?\n[ \t]*s32 {id} = [A-Za-z0-9_.() <>+&-]+;\r?\n",
                r"[ \t]*{cursor}->(?:rg|ba) = \(s16\) [A-Za-z0-9_.() <>+&-]+;\r?\n[ \t]*\}}[ \t]*\r?\n",
            ),
            cursor = cursor,
            id = IDENT
        );
        let pattern = re_m(&format!(
            concat!(
                r"^([ \t]*)\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) (\2)->y;\r?\n",
                r"[ \t]*({id}) = -\(s32\) \(u16\) (\2)->z;\r?\n",
                r"((?:{tex}){{2}})((?:{color}){{2}})",
                r"[ \t]*{cursor}->z = \(s16\) \(\4\);\r?\n",
                r"[ \t]*{cursor}\+\+;\r?\n",
            ),
            cursor = cursor,
            id = IDENT,
            tex = tex,
            color = color,
        ));
        let mut vertices = Vec::new();
        for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let input: String = group(clean, &hit, 2).iter().collect();
            let Some(input_type) = ordinary_screen_pointer_type(&part, &context, &input, &cursor)
            else {
                continue;
            };
            let tex_text: String = group(clean, &hit, 6).iter().collect();
            let colors = group(clean, &hit, 7);
            let color_text: String = colors.iter().collect();
            let casts: Vec<_> = cast
                .find_all(colors)
                .iter()
                .map(|hit| {
                    let (lo, hi) = span(hit, 0);
                    (lo, hi, vec![' '; hi - lo])
                })
                .collect();
            // Between the capture and its uses the only writes are to the
            // typed output payload and its distinct cursor.
            if source[start..end] != clean[start..end]
                || !tex_text.contains("->s")
                || !tex_text.contains("->t")
                || color_text.matches(&format!("{cursor}->rg")).count() != 1
                || color_text.matches(&format!("{cursor}->ba")).count() != 1
                || color_text.matches("->").count() != 2
                || color_text.contains("++")
                || color_text.contains("--")
                || calls.search(&edit(colors, &casts), 0).is_some()
                || identifier
                    .find_all(&clean[start..end])
                    .iter()
                    .any(|name| macro_named(group(&clean[start..end], name, 1)))
                || !local_depth(&part, start, group(clean, &hit, 4))
            {
                continue;
            }
            vertices.push(Vertex {
                start,
                end,
                input,
                input_type,
                uses: [span(&hit, 2), span(&hit, 3), span(&hit, 5)],
                after_texture: span(&hit, 6).1,
                indent: group(clean, &hit, 1).iter().collect(),
                newline: if clean[end - 2] == '\r' { "\r\n" } else { "\n" },
            });
        }
        for pair in vertices.windows(2) {
            let [current, next] = pair else { continue };
            if current.end != next.start || current.input == next.input {
                continue;
            }
            let indent = &current.indent;
            let newline = current.newline;
            let ty = &next.input_type;
            let input = &next.input;
            let mut edits: Vec<Edit> = vec![
                (
                    current.start,
                    current.start,
                    cs(&format!(
                        "{indent}{{{newline}{indent}{ty} *{local};{newline}"
                    )),
                ),
                (
                    current.after_texture,
                    current.after_texture,
                    cs(&format!("{indent}{local} = {input};{newline}")),
                ),
                (next.end, next.end, cs(&format!("{indent}}}{newline}"))),
            ];
            edits.extend(next.uses.iter().map(|&(lo, hi)| (lo, hi, cs(&local))));
            proposals.push((cs(FAMILY), edit(source, &edits)));
            if proposals.len() == 12 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "capture_next_vertex_input.variants" {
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
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;
typedef struct { s16 pad, x, y, z; s32 clip; } Screen;
extern Output *out;
extern Screen *a;
extern Screen *b;
"#;

    const VERTEX: &str = r#"*(s16 *)out = (u16) (u16) INPUT->x;
out->y = (s16) -(s16) (u16) INPUT->y;
depth = -(s32) (u16) INPUT->z;
out->t = (s16) t;
out->s = (s16) s;
{
s32 high = blue << 8;
out->ba = (s16) (high + alpha);
}
{
s32 high = red << 8;
out->rg = (s16) (high + green);
}
out->z = (s16) (depth);
out++;
"#;

    const START: &str = "void f(void) {\ns32 depth;\ns32 blue, alpha, red, green;\ns16 s, t;\n";

    fn fixture() -> String {
        format!(
            "{START}{}{}}}\n",
            VERTEX.replace("INPUT", "a"),
            VERTEX.replace("INPUT", "b")
        )
    }

    #[test]
    fn captures_next_inputs_after_texture_without_moving_cursor_publications() {
        let first = VERTEX.replace("INPUT", "a").replace(
            "out->s = (s16) s;\n",
            "out->s = (s16) s;\nnextScreenVertex = b;\n",
        );
        let second = VERTEX.replace("INPUT", "nextScreenVertex");
        let expected = format!("{START}{{\nScreen *nextScreenVertex;\n{first}{second}}}\n}}\n");
        assert_eq!(
            variants(&cs(&fixture()), &cs("f"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn admits_independent_depth_locals_with_the_same_spelling() {
        let first = VERTEX.replace("INPUT", "a");
        let second = VERTEX.replace("INPUT", "b");
        let declarations = START.replace("s32 depth;\n", "");
        let source = format!(
            "{declarations}{{\ns32 depth;\n{first}{second}}}\n{{\ns32 depth;\n{first}{second}}}\n}}\n"
        );
        assert_eq!(variants(&cs(&source), &cs("f"), &cs(HEADER)).len(), 2);
    }

    #[test]
    fn excludes_calls_gaps_and_volatile_inputs() {
        let source = fixture();
        for invalid in [
            source.replace("high + alpha", "high + sample()"),
            source.replace("out++;\n", "out++;\nobserve(out);\n"),
            source.replace("b->y", "a->y"),
            source.replace("s32 depth;", "volatile s32 depth;"),
        ] {
            assert!(variants(&cs(&invalid), &cs("f"), &cs(HEADER)).is_empty());
        }
        let volatile = HEADER.replace("extern Screen *b;", "extern volatile Screen *b;");
        assert!(variants(&cs(&source), &cs("f"), &cs(&volatile)).is_empty());
    }
}
