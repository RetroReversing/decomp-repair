"""Generators for compare_call_operand_local (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80011000", "update_proj"]


def source(rng, name):
    if rng.random() < 0.04:
        return common.c_text(rng, 20)
    if rng.random() < 0.14:
        ifs = "\n".join(
            f"    if (obj->lvl >= (fn{k}(x) != 0)) {{\n        hit({k});\n    }}"
            for k in range(13)
        )
        return f"/* é */\nvoid {name}(Obj *obj, int x) {{\n{ifs}\n}}\n"

    cast = rng.choice(["", "(u32)", "(s32)", "(unsigned int)", "(unsigned)", "(int)"])
    callee = rng.choice(["g", "check", "sizeof"])
    op = rng.choice(["!=", "=="])
    kind = rng.choice(["flag", "pick_op", "pick_bare", "lhs", "two_rel", "no_rel", "paren_rel"])
    if kind == "flag":
        cond = f"obj->lvl >= {cast}({callee}(x) {op} 0)"
    elif kind == "pick_op":
        cond = f"obj->lvl < {cast}(({callee}(x) {op} 0) ? 2 : 1)"
    elif kind == "pick_bare":
        cond = f"obj->lvl <= {cast}({callee}(x) ? -1 : 3)"
    elif kind == "lhs":
        cond = f"{cast}({callee}(x) {op} 0) > obj->lvl"
    elif kind == "two_rel":
        cond = f"a < b > ({callee}(x) != 0)"
    elif kind == "paren_rel":
        cond = f"((a < b) == ({callee}(x) != 0))"
    else:
        cond = f"({callee}(x) != 0)"

    extra_cond = rng.choice(["", " && ready", " || (a[0] == 1)", " ? 1 : 0"])
    if kind == "flag" and rng.random() < 0.15:
        cond = f"({callee}(x) != 0) ? 1 : 0"
        extra_cond = ""

    unclosed = rng.random() < 0.06
    if unclosed:
        return f"/* é */\nvoid {name}(Obj *obj, int x, int ready) {{\n    if ({cond}) {{\n        hit(1);\n"

    arm = rng.choice([
        "if ({c}) {{\n        hit(1);\n    }}",
        "if ({c}) {{\n        hit(1);\n    }} else {{\n        hit(2);\n    }}",
        "if ({c}) {{\n        hit(1);\n    }} else if (obj->lvl >= (h(x) != 0)) {{\n        hit(2);\n    }} else {{\n        hit(3);\n    }}",
        "if ({c})\n        hit(1);",
        "if ({c}) {{ hit(1); }} else if (x",
        "if (unclosed",
    ]).format(c=cond + extra_cond)
    collision = "    int call_operand;\n    int call_operand_;\n" if rng.random() < 0.25 else ""
    pp = "#if 1\n" if rng.random() < 0.05 else ""
    pp_end = "#endif\n" if pp else ""
    return f"/* é */\nvoid {name}(Obj *obj, int x, int ready) {{\n{collision}{pp}    {arm}\n{pp_end}}}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"compare_call_operand_local.variants": args}
