"""Generators for chain_load_scope (tests/module_diff.py): a chain load, identical if/else arms and a guard on an integer load."""
from . import common


def cases(rng):
    e, v, nx = "entry", rng.choice(["value", "v"]), "next"
    chain_t = rng.choice(["s32", "u8", "unsigned int", "const char", "void"])
    chain = rng.choice([f"{v} = *(*(({chain_t} **) (((char *) {e}) + 0x10)));", f"{v} = *( *( ( {chain_t} * * ) ({e}) ) );",
                        f"{v} = *(*(({chain_t} *) ({e})));", f"{v} = *(*(({chain_t} **) ({e}))) ;"])
    arm = f"    {chain}\n    {nx} = {e} + 0x28;"
    if rng.random() < .85:
        arm_b = arm
    else:
        arm_b = arm.replace("0x28", "0x2C")
    cond = rng.choice([e, f"{e} != 0", "f(e)", "(e = 1)", "e++"])
    arms = f"  if ({cond})\n  {{\n{arm}\n  }}\n  else\n  {{\n{arm_b}\n  }}\n"
    if rng.random() < .3:
        arms = f"  {chain}\n  {nx} = {e} + 0x28;\n"
    if rng.random() < .3:
        arms += "  " + f"if (g)\n  {{\n    s = 1;\n    t = 2;\n  }}\n  else\n  {{\n    s = 1;\n    t = 2;\n  }}\n"
    plains = "".join(rng.choice([f"  q = 1;\n", f"  r = {v};\n", "  z = h();\n", "  y = x + 1;\n"]) for _ in range(rng.randint(0, 2)))
    ity = rng.choice(["u8", "s16", "u32", "unsigned char", "signed int", "Field_u16", "float", "int"])
    op = rng.choice([f"(*(({ity} *) (((char *) gState) + 0x2D)))", f"(*(({ity} *) (g)))", f"*(({ity} *) g)", f"(*(({ity} *) f(g)))", f"(*((volatile {ity} *) g))", f"((*(({ity} *) g)))"])
    guard = rng.choice([f"  if (({op} != 0) && (({op}) == 0))\n  {{\n    sink({v});\n  }}\n", f"  if ({op} != 0)\n  {{\n    sink({v});\n  }}\n", f"  if (({v} == 1) && {op})\n  {{\n    sink({nx});\n  }}\n", "  if (c)\n  {\n    sink(1);\n  }\n"])
    pre = f"  {e} = *((void **) (((char *) gState) + 0x18));\n"
    src = f"extern void *gState;\nvoid f(void)\n{{\n  void *{e};\n  s32 {v};\n  void *{nx};\n{pre}{arms}{plains}{guard}  sink({nx});\n}}\n"
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    out = [src, rng.choice(["f"] * 19 + ["zz"])]
    if rng.random() < .08:
        out.append("arm")
    return out


FUNCTIONS = {"chain_load_scope.variants": cases}
