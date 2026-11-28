"""Generators for byte_offset_on_pointer (tests/module_diff.py): m2c's `*(offset + M2C_FIELD(p, T ***, N))` with its offset local."""
from . import common


def source(rng, name):
    off = rng.choice(["offset", "temp_s1", "i"])
    mult = rng.choice(["index * 4", "index * 4", "index << 2", "index * 0x4", "index * 2", "index", "index << 1", "(index * 4)", "index * 8", "index * 08" if rng.random() < .03 else "index * 4"])
    field = lambda: rng.choice([f"M2C_FIELD(arg0, void ***, 0xC)", "M2C_FIELD(arg0, s16 **, 0x10)", "M2C_FIELD(arg0, s32 **, 0x14)",
                                "M2C_FIELD(arg0, u8 **, 4)", "M2C_FIELD(arg0, void **, 8)", "M2C_FIELD(arg0, s32 *, 8)", "M2C_FIELD(arg0, void ****, 8)",
                                "M2C_FIELD(arg0, void ***)"])
    use = lambda: rng.choice([f"gValue = *({off} + {field()});", f"if (*({off} + {field()}) != 0) {{ x = 1; }}", f"*({off} + {field()}) = 0;",
                              f"*({off} + {field()}) += 1;", f"x = f(*({off} + {field()}));", f"return *({off} + {field()});", f"y == *({off} + {field()});",
                              f"gValue = *({off} + {field()}) ;"])
    uses = "".join("    " + use() + "\n" for _ in range(rng.randint(0, 3)))
    extra = rng.choice(["", "", f"    {off} += 1;\n", f"    {off}++;\n", f"    {off} = index * 4;\n", f"    --{off};\n", "    " + common.c_text(rng, 3) + "\n"])
    return f"void {name}(void *arg0, s32 index) {{\n    s32 {off};\n\n    {off} = {mult};\n{extra}{uses}}}\n"


def args(rng):
    name = rng.choice(["start", "func_80001000"])
    src = source(rng, name if rng.random() < .95 else "other")
    if rng.random() < .03:
        src = src.replace("M2C_FIELD", "X")
    return [src, name]


FUNCTIONS = {"byte_offset_on_pointer.variants": args}
