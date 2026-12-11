//! Bind the output pointer at the start of a fixed-point short-vector transform.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "early_vector_transform_pointer";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 111,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn candidate(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    if re(r"\bworkVector\b").search(clean, part.opening).is_some() {
        return None;
    }
    let declaration = re_m(&format!(
        r"^[ \t]*struct\s+({IDENT})\s+\{{\s*s32\s+x,\s*y,\s*z;\s*\}}\s+({IDENT});"
    ));
    let vectors = finditer(&declaration, clean, part.opening, part.end);
    let [vector] = vectors.as_slice() else {
        return None;
    };
    let tag: String = group(clean, vector, 1).iter().collect();
    let local: String = group(clean, vector, 2).iter().collect();
    let transform = format!(
        r"[ \t]*{IDENT} = [^;{{}}\n]+;\n[ \t]*if \({IDENT} < 0\) \{{\n[ \t]*{IDENT} \+= 0xFFF;\n[ \t]*\}}\n[ \t]*{IDENT}\.[xyz] = [^;{{}}\n]+;\n"
    );
    let run = re_m(&format!(
        r"^([ \t]*)({IDENT}) = {IDENT};\n(?:{transform}){{3}}[ \t]*({IDENT}) = {IDENT};\n[ \t]*{local}\.x = ({IDENT})\.x;\n[ \t]*{local}\.y = \(s32\) {IDENT}\.y;\n[ \t]*{local}\.z = \(s32\) {IDENT}\.z;\n[ \t]*[^;{{}}\n]+;\n[ \t]*{local}\.z = 0;\n[ \t]*{local}\.x = {local}\.x - [^;{{}}\n]+;\n[ \t]*{local}\.y -= [^;{{}}\n]+;\n[ \t]*{IDENT}\(&{local}\.x, &{local}\.x\);"
    ));
    let reference = re(&format!(r"\b{local}\b"));
    let field = re(&format!(r"\b{local}\.([xyz])\b"));
    let mut edits: Vec<Edit> = Vec::new();
    for m in finditer(&run, clean, part.opening, part.end) {
        if group(clean, &m, 2) != group(clean, &m, 3) || group(clean, &m, 2) != group(clean, &m, 4)
        {
            continue;
        }
        let (start, end) = (m[0]?, m[1]?);
        let input = &clean[start..end];
        let fields = field.find_all(input);
        if source[start..end] != *input || fields.len() != reference.find_all(input).len() {
            continue;
        }
        let lead: String = group(clean, &m, 1).iter().collect();
        let replacements: Vec<Edit> = fields
            .iter()
            .map(|hit| {
                let member = group(input, hit, 1)[0];
                (
                    hit[0].unwrap(),
                    hit[1].unwrap(),
                    cs(&format!("workVector->{member}")),
                )
            })
            .collect();
        let mut result = cs(&format!(
            "{lead}{{\n{lead}struct {tag} *workVector = &{local};\n"
        ));
        result.extend(edit(input, &replacements));
        result.extend(cs(&format!("\n{lead}}}")));
        edits.push((start, end, result));
    }
    (!edits.is_empty()).then(|| edit(source, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    candidate(source, name)
        .into_iter()
        .map(|source| (cs(FAMILY), source))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "early_vector_transform_pointer.variants" {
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

    const SOURCE: &str = r"void f(void) {
    struct LongVec { s32 x, y, z; } relative;
    position = input;
    t = position.x * factor;
    if (t < 0) {
        t += 0xFFF;
    }
    transformed.x = (t >> 12) + offset;
    t = position.y * factor;
    if (t < 0) {
        t += 0xFFF;
    }
    transformed.y = (t >> 12) + offset;
    t = position.z * factor;
    if (t < 0) {
        t += 0xFFF;
    }
    transformed.z = (t >> 12) + offset;
    position = transformed;
    relative.x = position.x;
    relative.y = (s32) position.y;
    relative.z = (s32) position.z;
    scale(relative.z);
    relative.z = 0;
    relative.x = relative.x - camera.x;
    relative.y -= camera.y;
    normalize(&relative.x, &relative.x);
}
";

    #[test]
    fn binds_the_output_before_the_transform() {
        let result: String = candidate(&cs(SOURCE), &cs("f")).unwrap().iter().collect();
        assert!(
            result.contains("*workVector = &relative;\n    position = input;"),
            "{result}"
        );
        assert!(
            result.contains("normalize(&workVector->x, &workVector->x);"),
            "{result}"
        );
    }

    #[test]
    fn declines_an_unrecognized_use_of_the_whole_vector() {
        let src = SOURCE.replace("scale(relative.z);", "scale(&relative);");
        assert!(candidate(&cs(&src), &cs("f")).is_none());
    }
}
