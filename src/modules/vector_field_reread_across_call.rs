//! Reuse the local vector's stored coordinate after a call, with the camera vector typed at its reads.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "vector_field_reread_across_call";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn candidate(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let scan = |pattern: &crate::pyre::Regex| finditer(pattern, clean, part.opening, part.end);
    let vector = re_m(&format!(
        r"^[ \t]*struct[ \t]+({IDENT})[ \t]*\{{[ \t]*s32[ \t]+x,[ \t]*y,[ \t]*z;[ \t]*\}}[ \t]*({IDENT});"
    ));
    let vectors = scan(&vector);
    let [vector] = vectors.as_slice() else {
        return None;
    };
    let tag: String = group(clean, vector, 1).iter().collect();
    let local: String = group(clean, vector, 2).iter().collect();

    let sequence = re_m(&format!(
        r"^([ \t]*)({IDENT}) = ({IDENT})\.x;\n[ \t]*{local}\.x = ({IDENT});\n[ \t]*{local}\.y = \(s32\) ({IDENT})\.y;\n[ \t]*{local}\.z = \(s32\) ({IDENT})\.z;\n[ \t]*[^\n;]*\bM2C_FIELD\(({IDENT}), s32 \*, 8\)[^\n;]*;\n[ \t]*{local}\.z = 0;\n([ \t]*{local}\.x = )({IDENT})( - M2C_FIELD\(({IDENT}), s32 \*, 0\);)"
    ));
    let hits = scan(&sequence);
    let first = hits.first()?;
    let camera: String = group(clean, first, 7).iter().collect();
    let mut edits: Vec<Edit> = Vec::new();
    for m in &hits {
        let temp = group(clean, m, 2);
        let upstream = group(clean, m, 3);
        if temp != group(clean, m, 4)
            || temp != group(clean, m, 9)
            || upstream != group(clean, m, 5)
            || upstream != group(clean, m, 6)
            || group(clean, m, 7) != group(clean, m, 11)
            || group(clean, m, 7) != cs(&camera)
        {
            return None;
        }
        let temp_name: String = temp.iter().collect();
        if scan(&re(&format!(r"\b{temp_name}\b"))).len() != 4 {
            return None;
        }
        let first_end = m[7]?.checked_add(3)?;
        edits.push((m[0]?, first_end + 1, Vec::new()));
        let upstream: String = upstream.iter().collect();
        edits.push((m[8]?, m[9]?, cs(&format!("{upstream}.x"))));
        edits.push((m[18]?, m[19]?, cs(&format!("{local}.x"))));
    }

    let decl = re_m(&format!(r"^[ \t]*(void[ \t]*\*){camera}[ \t]*;"));
    let init = re_m(&format!(r"^[ \t]*{camera} = ({IDENT});"));
    let reads = re(&format!(r"\bM2C_FIELD\({camera}, s32 \*, ([048])\)"));
    let declarations = scan(&decl);
    let assignments = scan(&init);
    let loads = scan(&reads);
    let ([declaration], [assignment]) = (declarations.as_slice(), assignments.as_slice()) else {
        return None;
    };
    if scan(&re(&format!(r"\b{camera}\b"))).len() != loads.len() + 2 {
        return None;
    }
    let typedef = format!("const struct {tag} *");
    edits.push((declaration[2]?, declaration[3]?, cs(&typedef)));
    let arg: String = group(clean, assignment, 1).iter().collect();
    edits.push((
        assignment[2]?,
        assignment[3]?,
        cs(&format!("({typedef}){arg}")),
    ));
    for m in &loads {
        let component = match group(clean, m, 1) {
            ['0'] => "x",
            ['4'] => "y",
            ['8'] => "z",
            _ => return None,
        };
        edits.push((m[0]?, m[1]?, cs(&format!("{camera}->{component}"))));
    }
    Some(edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    candidate(source, name)
        .into_iter()
        .map(|source| (cs(FAMILY), source))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "vector_field_reread_across_call.variants" {
        return None;
    }
    let choices = variants(&text(args[0]), &text(args[1]));
    Some(list(&choices, |(family, source)| {
        tuple(&[s(family), s(source)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r"void f(void *origin) {
    struct ShortVec { s16 x,y,z; } position;
    struct WideVec { s32 x, y, z; } relative;
    void *camera;
    s32 t;
    camera = origin;
    t = position.x;
    relative.x = t;
    relative.y = (s32) position.y;
    relative.z = (s32) position.z;
    global = scale(relative.z - M2C_FIELD(camera, s32 *, 8));
    relative.z = 0;
    relative.x = t - M2C_FIELD(camera, s32 *, 0);
    relative.y -= M2C_FIELD(camera, s32 *, 4);
    use(&relative.x, &relative.x);
}
";

    #[test]
    fn types_camera_and_rereads_stored_coordinate() {
        let result: String = candidate(&cs(SOURCE), &cs("f")).unwrap().iter().collect();
        assert!(result.contains("const struct WideVec *camera;"), "{result}");
        assert!(result.contains("    relative.x = position.x;"), "{result}");
        assert!(
            result.contains("    relative.x = relative.x - camera->x;"),
            "{result}"
        );
        assert!(result.contains("scale(relative.z - camera->z)"), "{result}");
    }

    #[test]
    fn preserves_a_temporary_with_other_reads() {
        let source = SOURCE.replace("use(&relative.x, &relative.x);", "use(&relative.x, t);");
        assert!(candidate(&cs(&source), &cs("f")).is_none());
    }
}
