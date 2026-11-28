"""Generators for call_pointer_argument_precompute (tests/module_diff.py): `f(P + K, ...);` right after a braced `if`."""
from . import common


def source(rng):
    ind = "    "
    out = ["void f(void *arg0, s32 c, f32 x) {"]
    if rng.random() < .8:
        out.append(ind + "void *p;")
    for _ in range(rng.randint(1, 4)):
        base = rng.choice(["arg0", "arg0", "p", "c", "q"])
        off = rng.choice(["0x24", "0x24", "8", "0x10", "0X1f", "010", "16"])
        rest = rng.choice([", 1, var_a2", ", 1", "", ", g(2)", ", x"])
        r = rng.random()
        if r < .7:
            cond = rng.choice(["!(x > 0.0f)", "c", "c == 1"])
            blk = rng.choice([f"{{\n{ind}    var_a2 = 0;\n{ind}}}", f"{{ var_a2 = 0; }}", f"{{\n{ind}    {base} = 1;\n{ind}}}"])
            out.append(f"{ind}if ({cond}) {blk}")
            if rng.random() < .1:
                out.append(f"{ind}else {{ c = 2; }}")
        elif r < .8:
            out.append(f"{ind}c = 3;")
        out.append(f"{ind}{rng.choice(['play', 'g'])}({base} + {off}{rest});")
        if rng.random() < .1:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"call_pointer_argument_precompute.variants": variants}
