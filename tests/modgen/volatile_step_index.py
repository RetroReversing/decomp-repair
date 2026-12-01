"""Generators for volatile_step_index: loops with volatile stepped cursors, a volatile pad and identical-arm guards (tests/test_volatile_step_index.py)."""
from . import common


def args(rng):
    name = rng.choice(["walk", "f"])
    vols = rng.choice(["    volatile s32 off3;\n    volatile s32 off6;\n", "    volatile s32 off3;\n    volatile s32 off6;\n", "    volatile u8 off3;\n    s32 off6;\n",
                       "    volatile s32 off3;\n"])
    pad = rng.choice(["    volatile s64 pad[2];\n", "", "    volatile s64 pad[2];\n    volatile int q[4];\n"])
    step_a = rng.choice(["off3 += 3;", "off3 += 3;", "off3++;", "off3 += 0x10;"])
    step_b = "off6 += 6;"
    both = "off6" in vols
    body_steps = f"{step_a}\n                i += 1;\n" + (f"                {step_b}\n" if both else "")
    arm_b = body_steps if rng.random() < .85 else body_steps.replace("i += 1", "i += 2")
    guard = rng.choice(["*(s32 *) ((u8 *) arg0 + 0x4C)", "c", "x & 1"])
    use6 = "out[0] = *(s32 *) (table + off6);" if both else "out[0] = *(s32 *) (table + off3);"
    src = f"""
void {name}(void *arg0, u8 *table, s32 *out) {{
    s32 i;
{vols}{pad}    s32 n;
    n = *(u16 *) ((u8 *) arg0 + 0x40); i = 0;
    if (n > 0) {{
        {rng.choice(["off3 = 0; off6 = 0;" if both else "off3 = 0;", "off3 = 0;" + (" off6 = 0;" if both else ""), "off3 = 1;" if rng.random() < .1 else "off3 = 0;" + (" off6 = 0;" if both else "")])}
        do {{
            if (*(u8 *) ((u8 *) arg0 + 0x48) & 4) {{
                {use6}
            }} else {{
                out[1] = *(s32 *) (table + off3);
            }}
            if ({guard}) {{
                {body_steps}            }} else {{
                {arm_b}            }}
        }} while (i < *(u16 *) ((u8 *) arg0 + 0x40));
    }}
}}
"""
    if rng.random() < .08:
        src = src.replace("table + off6", "(s32) &off6", 1)
    if rng.random() < .05:
        src = src.replace("off3 += 3;", "off3 -= 3;", 1)
    if rng.random() < .05:
        src = src.replace("volatile ", "", 1)
    return [src, name if rng.random() < .96 else "other"]


FUNCTIONS = {"volatile_step_index.variants": args}
