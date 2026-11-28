"""Generators for repeated_index_argument: drop trailing repeated index arg and clear prototype."""
from . import common


def args(rng):
    name = rng.choice(["func_80004000", "update_label", "func_80004000", "missing"])
    if rng.random() < 0.04:
        return [common.c_text(rng, 20), name]

    protos = []
    for cname, ret in [("fmt_a", "void"), ("fmt_b", "extern int *"), ("fmt_c", "static s32"), ("no_semi", "void")]:
        if cname == "no_semi":
            protos.append("void no_semi(s32 a, s32 i) { return; }")
        elif rng.random() < 0.9:
            protos.append(f"{ret} {cname}(char *buf, s32 idx);")

    last_forms = [
        ("i", "i"),
        ("(i)", "i"),
        ("((u8) i)", "i"),
        ("(s32)(u16)(i)", "i"),
        ("s->idx", "s->idx"),
        ("((Node *)p)->idx", "((Node*)p)->idx"),
        ("((Node *) p)->sub.idx", "((Node*)p)->sub.idx"),
        ("i + 1", "i"),
        ("get(i)", "i"),
        ("123", "123"),
    ]

    calls = []
    callees_pool = ["fmt_a", "fmt_b", "fmt_c", "fmt_a", "fmt_b", "no_semi", "undeclared", "if", "while", "sizeof", "M2C_FIELD"]
    for _ in range(rng.randint(1, 5)):
        cname = rng.choice(callees_pool)
        last_expr, key = rng.choice(last_forms[:7] if rng.random() < 0.8 else last_forms[7:])
        earlier = rng.choice([
            f"table + {key} * 50, fmt",
            f"buf[{key}]",
            f"/* c */ table + {key} * 50, fmt",
            f"fmt_b(buf, {key})",
            f"table + {key}2",
            f"p->{key}",
            f"p.{key}",
            "single_arg",
        ])
        comment_last = "/* c */ " if rng.random() < 0.08 else ""
        if rng.random() < 0.1 or earlier == "single_arg":
            calls.append(f"    {cname}({last_expr});")
        else:
            calls.append(f"    {cname}({earlier}, {comment_last}{last_expr});")

    fn_name = "func_80004000" if name == "missing" else name
    src = "\n".join(protos) + f"\nvoid {fn_name}(s32 i, Node *p) {{\n" + "\n".join(calls) + "\n}\n"
    return [src, name]


FUNCTIONS = {"repeated_index_argument.variants": args}
