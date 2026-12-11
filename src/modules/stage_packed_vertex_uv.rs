//! Stage contiguous texture bytes before constructing the display-list packets.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_packed_vertex_uv";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 112,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn candidate(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    if re(r"\bfaceUV[0-7]\b").search(clean, part.opening).is_some() {
        return None;
    }
    let vertex = re_m(&format!(
        r"^[ \t]*\*\(s16 \*\)({IDENT}) = [^;\n]+;\n[ \t]*\1->y = [^;\n]+;\n[ \t]*\1->z = [^;\n]+;\n[ \t]*\1->s = ([^;\n]+);\n[ \t]*\1->t = ([^;\n]+);\n[ \t]*\1->rg = [^;\n]+;\n[ \t]*\1->ba = [^;\n]+;\n[ \t]*\1\+\+;\n"
    ));
    let read = re(&format!(
        r"^\(s16\) \(M2C_FIELD\(({IDENT}), u8 \*, ([0-6])\) \* 0x10\)$"
    ));
    let vertices = finditer(&vertex, clean, part.opening, part.end);
    let runs = vertices.chunk_by(|left, right| left[1] == right[0]);
    let phase = re_m(&format!(r"^[ \t]*if \({IDENT} (==|!=) 0x60\) \{{"));
    let mut previous_end = part.opening + 1;
    let mut edits: Vec<Edit> = Vec::new();
    let mut max_coordinates = 0;
    for run in runs {
        let first = run.first()?[0]?;
        let region = &clean[previous_end..first];
        let region_base = previous_end;
        previous_end = run.last()?[1]?;
        if !matches!(run.len(), 3 | 4) {
            continue;
        }
        let mut scratch = None;
        let ncoords = if run.len() == 4 { 7 } else { 6 };
        let mut reads = Vec::new();
        for (index, (row, field)) in run.iter().flat_map(|row| [(row, 2), (row, 3)]).take(ncoords).enumerate() {
            let expr = group(clean, row, field);
            let Some(found) = read.search(expr, 0) else { break };
            let buffer = group(expr, &found, 1);
            if group(expr, &found, 2) != [char::from_digit(index as u32, 10)?]
                || scratch.is_some_and(|earlier| earlier != buffer)
            {
                break;
            }
            scratch = Some(buffer);
            reads.push((row[2 * field]?, row[2 * field + 1]?));
        }
        if reads.len() != ncoords {
            continue;
        }
        let scratch: String = scratch?.iter().collect();
        let Some(flag) = phase.find_all(region).into_iter().last() else { continue };
        let flag_start = flag[0]?;
        let sign = group(region, &flag, 1);
        let store = re_m(&format!(
            r"^[ \t]*M2C_FIELD\({scratch}, u16 \*, [0246]\) = [^;\n]+;\n"
        ));
        let tail_t = group(clean, run.last()?, 3);
        let tail_t: String = tail_t.iter().collect();
        let anchor = if sign == cs("==") {
            if ncoords == 7 {
                if re(&format!(r"^{IDENT}$")).search(&cs(&tail_t), 0).is_none() {
                    continue;
                }
                let tail_capture = re_m(&format!(
                    r"^[ \t]*{tail_t} = M2C_FIELD\({scratch}, u8 \*, 7\) \* 0x10;"
                ));
                let Some(hit) = tail_capture.find_all(&region[..flag_start]).into_iter().last() else { continue };
                hit[0]?
            } else {
                flag_start
            }
        } else {
            let stores = finditer(&store, region, flag_start, region.len());
            if stores.len() != run.len() {
                continue;
            }
            stores.last()?[1]?
        };
        let gap = &region[anchor..];
        let scratch_store = re(&format!(
            r"(?:M2C_FIELD\({scratch},[^;\n]+\)|\b{scratch})\s*=(?!=)"
        ));
        let call = re(&format!(r"\b({IDENT})\s*\("));
        if scratch_store.search(gap, 0).is_some()
            || call.find_all(gap).iter().any(|hit| !matches!(
                group(gap, hit, 1).iter().collect::<String>().as_str(),
                "if" | "M2C_FIELD"
            ))
        {
            continue;
        }
        let mut setup = String::new();
        let order: &[usize] = if ncoords == 7 { &[0, 1, 4, 2, 3, 5, 6] } else { &[0, 1, 2, 3, 4, 5] };
        for index in order {
            setup.push_str(&format!("faceUV{index} = M2C_FIELD({scratch}, u8 *, {index}) * 0x10;\n"));
        }
        let insertion = region_base + anchor;
        edits.push((insertion, insertion, cs(&setup)));
        for (index, (start, end)) in reads.into_iter().enumerate() {
            edits.push((start, end, cs(&format!("faceUV{index}"))));
        }
        max_coordinates = max_coordinates.max(ncoords);
    }
    if max_coordinates == 0 {
        return None;
    }
    let declarations: String = (0..max_coordinates).map(|index| format!("s16 faceUV{index};\n")).collect();
    let begin = part.opening + 1;
    edits.push((begin, begin, cs(&format!("\n{declarations}"))));
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    candidate(source, name).into_iter().map(|source| (cs(FAMILY), source)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_packed_vertex_uv.variants" {
        return None;
    }
    let choices = variants(&text(a[0]), &text(a[1]));
    Some(list(&choices, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_all_six_coordinates_before_the_packet_writes() {
        let mut c = String::from("void f(int mode) {\nif (mode == 0x60) {\npacket->w0 = 1;\n}\n");
        for i in 0..3 {
            c.push_str(&format!(
                "*(s16 *)v = x;\nv->y = y;\nv->z = z;\nv->s = (s16) (M2C_FIELD(uv, u8 *, {}) * 0x10);\nv->t = (s16) (M2C_FIELD(uv, u8 *, {}) * 0x10);\nv->rg = rg;\nv->ba = ba;\nv++;\n",
                2 * i, 2 * i + 1
            ));
        }
        c.push_str("}\n");
        let output: String = candidate(&cs(&c), &cs("f")).unwrap().iter().collect();
        assert!(output.contains("faceUV5 = M2C_FIELD(uv, u8 *, 5) * 0x10;\nif (mode"));
        assert!(output.contains("v->t = faceUV5;"));
        let unsafe_source = c.replace("packet->w0 = 1;", "rebuild_uv();");
        assert!(candidate(&cs(&unsafe_source), &cs("f")).is_none());
    }
}
