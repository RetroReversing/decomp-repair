"""Generators for helper_live_arguments (tests/module_diff.py): `helper();` after address-like assignments, with its `(void)`/`()` prototype."""
from . import common


def cases(rng):
    callee = rng.choice(["helper", "func_80001000", "g_init"])
    proto = rng.choice([f"void {callee}(void);", f"extern void {callee}();", f"s32 {callee}( );", f"void {callee}(s32 a);", f"static void {callee}( void );", ""])
    locals_ = ["nodes", "entry", "header", "p", "q"]
    lines = [proto, "void f(void) {", "    s32 nodes;"]
    for _ in range(rng.randint(0, 7)):
        v = rng.choice(locals_)
        rhs = rng.choice(["a + 4", "obj->next", "base + 0x10", "3", "g()", "x->y", "q + r", "obj", "0", "f2() + 1", "b == c"])
        lines.append(f"    {v} = {rhs};" if rng.random() < .93 else f"    {v}={rhs} ;")
        if rng.random() < .1:
            lines.append(rng.choice(["    // " + callee + "();", "    /* x = a + b; */", common.c_text(rng, 3)]))
    for _ in range(rng.randint(1, 3)):
        lines.append(rng.choice([f"    {callee}();", f"    {callee}();", f"{callee}( );", f"    {callee}(1);", f"    x = {callee}();"]))
        if rng.random() < .5:
            lines.append(f"    {rng.choice(locals_)} = {rng.choice(['a + 4', 'obj->next', 'b + c'])};")
    lines.append("}")
    return ["\n".join(lines), "f" if rng.random() < .95 else "h", rng.choice(["", "", "mips", "mips2", "arm"])]


FUNCTIONS = {"helper_live_arguments.variants": cases}
