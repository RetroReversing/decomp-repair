"""Generators for found_value_return: a search with a result variable (`result = NULL;`, `result = found;`, `return result;`),
with the assignment inside nested blocks ending in `return`, declarations as pointers or scalars, NULL or 0 initialisers, and mutations
that make the rewrite decline (a loop exit, a changed value, a second found value, a global value, labels)."""
from . import common

C = common.test_constants("found_value_return")
SAVED = C["SAVED"]


def search(rng):
    res = rng.choice(["var_v0", "result", "r"])
    cur = rng.choice(["list", "cur", "p"])
    empty = rng.choice(["NULL", "NULL", "0", "((void *)0)"])
    kind = rng.choice(["s32 *", "void *", "Node *", "int"])
    ret = rng.choice(["return var;", "return var;", "return var;"]).replace("var", res)
    extra = rng.choice(["", "if (key == 1) {\n return RES;\n }\n", "if (key == 2) { cnt++; }\n", "goto done;\n", "break;\n", "cur2 = 1;\n"]).replace("RES", res)
    inner = rng.choice([f"{res} = {cur};", f"{res} = (void *){cur};", f"{res} = {cur} + 1;", f"{res} = global;", f"{res} = {empty};"])
    tail = rng.choice([f"{ret}\n", f"{ret}\n", "x();\n" + ret + "\n", ""])
    top = rng.choice(["", "x = 1;\n", f"{res} = {empty};\n"])
    decls = f"{kind}{res};\n"
    if rng.random() < .8:
        decls += f"{kind}{cur};\n" if rng.random() < .3 else ""
    params = rng.choice([f"s32 *{cur}, s32 key", f"Node *{cur}, int key", "int key", f"s32 *{cur}, int key, int cnt"])
    return (f"{kind}f({params}) {{\n{decls}\n{res} = {empty};\n{top}while (*{cur} != 0) {{\nif (*{cur} == key) {{\n{inner}\n{extra}"
            f"{tail}}}\n{cur}++;\n}}\n{ret}\n}}\n")


EDITS = [
    ("            return var_v0;\n        }\n        list++;", "        }\n        list++;"), ("if (key == 1) {", "list += 1;\n            if (key == 1) {"),
    ("var_v0 = NULL;", "var_v0 = list + 1;"), ("var_v0 = NULL;", "var_v0 = 0;"), ("var_v0 = list;", "var_v0 = list; goto out;"),
    ("        list++;", "        list++;\nout:"), ("s32 *var_v0;", "s32 *var_v0;\n    s32 x;"), ("return var_v0;\n}", "x = var_v0;\n    return var_v0;\n}"),
    ("var_v0 = list;", "var_v0 = list;\n            var_v0 = 0;"), ("while (*list != 0)", "while (*list != 0 && key)"),
    ("            return var_v0;\n        }\n        list++;", "            list = 0;\n            return var_v0;\n        }\n        list++;"),
    ("            return var_v0;\n        }\n        list++;", "            break;\n        }\n        list++;"), ("s32 *f(", "static s32 *f("),
]


def args(rng):
    r = rng.random()
    if r < .45:
        src = common.mutate(rng, SAVED, EDITS, rounds=(0, 0, 1, 1, 2))
    else:
        src = search(rng)
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, "f" if rng.random() < .97 else "other"]


FUNCTIONS = {"found_value_return.variants": args}
