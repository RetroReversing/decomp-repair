"""Generators for guard_load_split: a conjunction ending in a float compare with a load first in its body, and a copied loop bound."""
from . import common


def generate(rng):
    glob = rng.choice(["gTotal", "gCount", "other"])
    ty = rng.choice(["u32", "s32", "unsigned int", "s16"])
    ext = rng.choice([f"extern {ty} {glob};", f"extern volatile {ty} {glob};", f"{ty} {glob};", f"extern struct S {glob};"])
    var = rng.choice(["total", "n", glob])
    bound = rng.choice([f"    {ty} {var} = {glob};\n", f"    unsigned {var} = {glob};\n", f"    {var} = {glob};\n", ""])
    guard_var = rng.choice([var, glob, "best"])
    guard = rng.choice([f"    if (best < {guard_var}) {{\n        do {{ i += 1; }} while (i < {var});\n    }}\n",
                        f"    if (k < {guard_var}) {{\n        x = 1;\n    }}\n", f"    if (k < {guard_var}) {{ x = 1; }} else {{ y = 2; }}\n",
                        "    if (z(1)) {\n        i = 2;\n    }\n"])
    conj = rng.choice(["(((*slot) != NULL) && ((*slot) != self)) && (!((*((f32 *)(((char *)(*slot)) + 0x74))) <= 0.0f))",
                       "a && b && c < 3.0f", "a && b", "(a && b) && c == d", "a && !b", "a < b", "((p != NULL)) && (q >= 1)", "x && y && z && w > 1"])
    load = rng.choice(["other = FIELD(*slot, void *, 0x6C);", "kind = *((u16 *)(((char *)(*slot)) + 0x78));", "other = f(x);", "other = M2C_FIELD(p, s32 *, 4);",
                       "v = x++;", "w = q == 3;", "c = *p;", "other = *slot + c;", "m = *q"])
    rest = rng.choice(["\n            best = other;\n        ", "\n            kind = 1;\n        ", " "])
    ifelse = rng.choice(["", "", "", " else { q = 2; }"])
    src = (f"{ext}\nextern void *gList[];\n\nvoid *f(void *self, s32 flags) {{\n    void *other;\n    void *best;\n{bound}    s32 i;\n    u16 kind;\n\n    i = 0;\n"
           f"{guard}    for (i = 0; i < 4; i++) {{\n        void **slot = &gList[i];\n        if ({conj})\n        {{\n            {load}{rest}}}{ifelse}\n    }}\n    return best;\n}}\n")
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"guard_load_split.variants": generate}
