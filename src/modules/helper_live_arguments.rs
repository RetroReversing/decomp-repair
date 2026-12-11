//! Compatibility entry for the retired speculative helper argument repair.


type Text = Vec<char>;

/// Keep the registry entry callable while callers migrate off this family.
///
/// A void parameter list forbids adding arguments. An old-style declaration
/// leaves the parameter types unspecified but still requires a matching
/// argument count at the definition. Nearby assignments establish neither
/// that count nor the values that should be passed. Evaluating a new
/// argument can itself read an uninitialized or volatile object.
pub fn variants(_source: &[char], _name: &[char], _arch: &[char]) -> Vec<(Text, Text)> {
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "helper_live_arguments.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::registry::{self, Context};
    use crate::value::Value;

    #[test]
    fn the_registry_does_not_turn_a_void_prototype_into_an_unprototyped_call() {
        let source = "extern void refresh(void);
void f(char *base, volatile char *input) {
    char *p;
    int offset;
    p = base + 4;
    offset = *input + 1;
    refresh();
}";
        let context = Context::new(source, "f").with("arch", Value::str("mips"));
        assert!(registry::run("helper_live_arguments", &context).unwrap().is_empty());
    }

    #[test]
    fn an_old_style_declaration_does_not_authorize_reads_of_branch_locals() {
        let source = "extern void refresh();
void f(int ready, char *base) {
    char *p;
    char *q;
    if (ready) {
        p = base + 4;
        q = base + 8;
        *p = *q;
    }
    refresh();
}";
        let context = Context::new(source, "f").with("arch", Value::str("mips"));
        assert!(registry::run("helper_live_arguments", &context).unwrap().is_empty());
    }
}
