"""Generators for address_indexed_global (tests/module_diff.py)."""
from . import common

NAMES = ["menu", "func_80003000", "load_page"]


def source(rng, name):
    if rng.random() < 0.06:
        return common.c_text(rng, 20)
    ty1 = rng.choice(["u8 **", "s32 *", "struct Foo *"])
    ty2 = rng.choice(["s32", "const char *", "u8 ** "])
    sym1, sym2 = "D_80001000", "gTable"
    decl1 = f"extern {ty1}{sym1};\n"
    decl2 = f"extern {ty2} {sym2} ;\n" if rng.random() < 0.5 else ""
    plain1 = rng.choice([
        f"    first({sym1});",
        f"    if (cond && {sym1}) {{ first({sym1}); }}",
        f"    first(&{sym1});",
        f"    first(p->{sym1});",
        f"    first(p.{sym1});",
    ])
    idx1 = rng.choice([
        f"    list((&{sym1})[page]);",
        f"    list(( & {sym1} )[page]);",
        f"    list((&{sym1}));",
    ])
    body2 = f"    use({sym2});\n    list((&{sym2})[page]);\n" if decl2 else ""
    outside = f"\nvoid helper(void) {{ use({sym1}); }}\n" if rng.random() < 0.15 else ""
    local_decl = f"    extern s32 {sym2};\n" if decl2 and rng.random() < 0.15 else ""
    unclosed = "" if rng.random() < 0.94 else "\n    if (1) {\n"
    return (f"/* é */\n{decl1}{decl2}void {name}(s32 page) {{\n{local_decl}"
            f"{plain1}\n{idx1}\n{body2}    /* \"(&{sym1})[0]\" */{unclosed}\n}}{outside}\n")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"address_indexed_global.variants": args}
