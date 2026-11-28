"""Generators for guard_conjunct_hoist_split (tests/module_diff.py)."""
from . import common

NAMES = ["draw", "func_80009000", "spawn"]


def source(rng, name):
    if rng.random() < 0.05:
        return common.c_text(rng, 20)
    decl_kind = rng.choice([
        "    Particle *p;\n",
        "    const u8 *p, *q;\n",
        "    register s32 p;\n",
        "    struct S *p;\n",
        "    s32 x;\n",
    ])
    if rng.random() < 0.15:
        c_parts = [f"c{k} == 0" for k in range(10)]
    else:
        c_parts = rng.sample(
            ["paused == 0", "count < 100", "blocked == 0", "matrices < 0x80", "(a || b)", "p != 0"],
            rng.randint(2, 4),
        )
    if rng.random() < 0.12:
        cond = f"{c_parts[0]} || {c_parts[1]}"
    elif rng.random() < 0.08:
        cond = f"{c_parts[0]} ? 1 : {c_parts[1]}"
    else:
        cond = " /* é */ && ".join(c_parts)
    rhs = rng.choice(["pool", "&gTable", "(const u8 *) pool", "-1", "-2.5f", "head->next", "foo()"])
    braceless = "    if (a && b) use(a);\n" if rng.random() < 0.12 else ""
    prefix = "    if (other) { }\n    else if" if rng.random() < 0.2 else "    if"
    else_tail = " else {\n        other();\n    }" if rng.random() < 0.15 else ""
    after_read = rng.choice(["", "", "", "    use(p);\n", "    use(&p);\n", "    if (a & &p) {}\n", "    if (a && p) {}\n"])
    return (f"/* é */\nvoid {name}(s32 a, s32 b) {{\n{decl_kind}{braceless}"
            f"{prefix} ({cond}) {{\n"
            f"        p = {rhs};\n"
            f"        pos[0] = p->x / 1.8f;\n\n"
            f"        put(pos[0]);   \n"
            f"    }}{else_tail}\n{after_read}}}\n")


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"guard_conjunct_hoist_split.variants": args}
