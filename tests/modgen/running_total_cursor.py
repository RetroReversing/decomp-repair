"""Generators for running_total_cursor (tests/module_diff.py): `p = alloc(sum, K)` followed by a cursor chain of temporaries."""
from modgen.common import c_text

TYPES = ["void *", "void *", "char *", "s32", "int", "u8 *", "unsigned int", "float *", "long", "unsigned"]


def nested_sum(rng):
    terms = rng.sample(["0xB8", "x", "a", "b", "c", "4", "g(1)", "(a * 2)", "d"], rng.randint(3, 6))
    if rng.random() < .1:
        terms.append("0x21")
    expr = terms[0]
    for t in terms[1:]:
        expr = f"({expr} + {t})" if rng.random() < .7 else f"{expr} + {t}"
    return expr


def args(rng):
    kind = rng.choice(TYPES[:5] * 4 + TYPES)
    ptr = "*" in kind
    vars_ = ["p", "q1", "q2", "q3"]
    decls = "".join(f"    {kind}{'' if kind.endswith('*') else ' '}{v};\n" for v in vars_)
    if rng.random() < .1:
        decls = decls.replace("q2;", "q2, q9;")
    decls += "    s32 x;\n"
    indent = rng.choice(["        ", "    ", "\t\t"])
    step = lambda k, j, e: f"{indent}{k} = {j} + {e};\n"
    chain = step("q1", "p", rng.choice(["0xB8", "x", "4"])) + f"{indent}*(void **) (obj + 0x54) = q1;\n"
    chain += step("q2", "q1", rng.choice(["x", "b", "8"])) + f"{indent}*(void **) (obj + 0x58) = q2;\n"
    if rng.random() < .7:
        chain += step("q3", "q2", rng.choice(["b", "a + 1", "x = 2"])) + f"{indent}h(q3);\n"
    if rng.random() < .15:
        chain += f"{indent}h(q1);\n"
    if rng.random() < .15:
        chain = f"{indent}while (b--) {{\n{chain}{indent}}}\n"
    if rng.random() < .1:
        chain = f"{indent}for (;;) {{ {chain} }}\n"
    pre = rng.choice(["", f"{indent}x = a * 4;\n", f"{indent}h(p);\n", ""])
    call = f"{indent}p = alloc({nested_sum(rng)}, 0x21);\n"
    if rng.random() < .08:
        call = call.replace("alloc", "p")
    if rng.random() < .08:
        call = call.replace(";", " ;", 1)
    block = f"{pre}{call}{indent}if (p != 0)\n{indent}{{\n{chain}{indent}}}\n"
    src = f"void *alloc(s32, s32);\nvoid fill(void *obj, s32 a, s32 b)\n{{\n{decls}    if (obj)\n    {{\n{block}    }}\n}}\n"
    if rng.random() < .05:
        src = src.replace("\n}\n", "\n", 1)
    return [src, rng.choice(["fill"] * 19 + ["other"])]


def terms_args(rng):
    return [rng.choice([nested_sum(rng), "a + b", "a++ + b", "((a + b) + c)", "a", "(a + b) + (c + d)", "a + (b + c)", "", " ( ) ", "a + + b", c_text(rng, 5)])]


FUNCTIONS = {"running_total_cursor.variants": args, "running_total_cursor._terms": terms_args}
