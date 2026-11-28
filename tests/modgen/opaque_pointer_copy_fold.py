"""Generators for opaque_pointer_copy_fold (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_8000D000", "snd_play"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        decls = "    void *p0;\n" + "".join(f"    void *p{k};\n" for k in range(1, 6))
        copies = "".join(f"    p{k} = p0;\n" for k in range(1, 6))
        uses = "".join(f"    use(p{k});\n" for k in range(1, 6))
        return f"/* é */\nvoid {name}(void) {{\n{decls}{copies}{uses}}}\n"
    if rng.random() < 0.10:
        return (
            "/* é */\n"
            f"void {name}(void) {{\n"
            "    void *p0;\n    void *p1;\n    void *p2;\n"
            "    p1 = p0;\n    p2 = p1;\n"
            "    use(p1);\n    use(p2);\n"
            "}\n"
        )
    alias = rng.choice(["p1", "copy", "while"])
    origin = rng.choice(["p0", "p1", "missing"])
    mode = rng.choice(["ok"] * 7 + [
        "unclosed", "nested_fn", "dup_decl", "inner_decl", "one_hit",
        "not_copy", "shadow", "macro_name", "macro_call", "do_wrapper",
        "unbraced", "use_before_end", "scope_escape", "between_goto",
        "between_label", "addr_alias", "origin_mut", "alias_mut_after",
        "alias_mut_before", "dup_output",
    ])
    decls = [f"    void *{origin};" if origin != "missing" else "", f"    void *{alias};"]
    if mode == "dup_decl":
        decls.append(f"    void *{alias};")
    if mode == "inner_decl":
        decls = [f"    void *{origin};", f"    {{\n        void *{alias};\n        {alias} = {origin};\n        use({alias});\n    }}"]
    hdr_macro = "#define M(x) save(x)\n" if mode == "macro_call" else ""
    if mode == "macro_name":
        hdr_macro = f"#define {alias} OTHER\n"
    body = []
    if mode == "nested_fn":
        body.append("    void inner(void) {}")
    if mode == "not_copy":
        body.append(f"    use({alias});\n    use({alias});")
    elif mode == "one_hit":
        body.append(f"    {alias} = {origin};")
    elif mode == "do_wrapper":
        body.append(f"    do {{ {alias} = {origin}; }} while (0);")
    elif mode == "unbraced":
        body.append(f"    if (cond)\n        {alias} = {origin};")
    elif mode == "scope_escape":
        body.append(f"    {{\n        {alias} = {origin};\n        use({alias});\n    }}")
    else:
        body.append(f"    {alias} = {origin};")
    if mode == "shadow":
        body.append(f"    {{\n        int {alias};\n        use({alias});\n    }}")
    if mode == "macro_call":
        body.append(f"    M({alias});")
    if mode == "between_goto":
        body.append("    goto done;")
    elif mode == "between_label":
        body.append("lbl:")
    if mode == "addr_alias":
        body.append(f"    use(&{alias});")
    if mode == "origin_mut":
        body.append(f"    {origin} = 0;")
    if mode == "alias_mut_after":
        body.append(f"    {alias}++;")
    elif mode == "alias_mut_before":
        body.append(f"    ++{alias};")
    elif mode not in ("one_hit", "inner_decl"):
        body.append(f"    use({alias});")
    if mode == "dup_output":
        decls.append("    void *p2;")
        body = [f"    {alias} = {origin};", f"    p2 = {origin};", f"    use({alias});", "    use(p2);"]
    end = "" if mode == "unclosed" else "}\n"
    return f"{hdr_macro}/* é */\nvoid {name}(int cond) {{\n" + "\n".join(d for d in decls if d) + "\n" + "\n".join(body) + "\n" + end


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    a = [source(rng, fn), name]
    if rng.random() < 0.7:
        hdr = rng.choice([
            "", "", "", "", "",
            "/* é */",
            "#define MULTILINE 1 \\\n  + 2",
            None,
            '#include "x.h"',
            "#include_next <x.h>",
            '#import "x.h"',
            "#define p1 other",
        ])
        a.append(hdr)
        if rng.random() < 0.6:
            flg = rng.choice([
                None, [], ["-O2"],
                ["-DFOO=1"], ["-include", "a.h"], ["-imacros", "b.h"],
                ["-Wp,foo"], ["-Xpreprocessor", "-DFOO"], ["@flags"],
            ])
            a.append(flg)
    return a


FUNCTIONS = {"opaque_pointer_copy_fold.variants": args}
