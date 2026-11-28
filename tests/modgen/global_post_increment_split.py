"""Generators for global_post_increment_split (tests/module_diff.py)."""
from . import common

NAMES = ["record", "func_80002000", "push"]


def source(rng, name):
    if rng.random() < 0.06:
        return common.c_text(rng, 20)
    pre = rng.choice(["", "extern u16 sIndex;\nextern u32 sBuffer[];\n", "/* é */\nextern s32 gIdx;\n"])
    is_local = rng.random() < 0.2
    param = ", s32 sIndex" if is_local and rng.random() < 0.5 else ""
    loc_decl = "    s32 sIndex = 0;\n" if is_local and not param else ""
    disq = rng.choice(["", "", "", "", "    asm(\"nop\");\n", "    __asm__(\"nop\");\n", "    volatile s32 v = 0;\n"])
    n_sites = rng.choice([1, 2, 3, 10])
    stmts = []
    for k in range(n_sites):
        arr = rng.choice(["sBuffer", "ring->items", "st.buf", "p->head->items"])
        idx = rng.choice(["sIndex", "ring->head", "st.idx", "a.b->c"])
        step = rng.choice(["++", "--"])
        val = rng.choice(["word", "word + /* é */ 1", "sIndex", "a.sIndex", "other"])
        op = rng.choice(["=", "=", "=", "=", "+=", "=="])
        style = rng.choice(["block", "block", "inline", "unbraced"])
        line = f"{arr}[{idx}{step}] {op} {val};"
        if style == "block":
            stmts.append(f"    {line}")
        elif style == "inline":
            stmts.append(f"    {{ {line} }}")
        else:
            stmts.append(f"    if (word) {line}")
    if rng.random() < 0.15:
        stmts.append("    return sIndex;")
    return f"{pre}void {name}(u32 word{param}) {{\n{loc_decl}{disq}" + "\n".join(stmts) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name]


FUNCTIONS = {"global_post_increment_split.variants": args}
