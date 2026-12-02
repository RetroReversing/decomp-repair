"""Generators for narrow_byte_phase_order (tests/module_diff.py): a handler's scratch word masked once and scaled by 16 later."""
from modgen.common import mutate

SOURCE = '''#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
s32 pan(void *, void *);
void f(void *p, u8 byte, int pitch) {
    s32 scratch;
    u8 channel;
    u8 phase;
    s32 bend;
    channel = byte & 0xF;
    scratch = pan(p, p);
    use(scratch & 0xFF);
    phase = (channel & 0xFF);
    scratch = phase * 0x10;
    bend = ((pitch + (byte << 7)) - 0x2000); bend = M2C_FIELD((scratch + M2C_FIELD(p, s32 *, 0x60)), s16 *, 4) * bend;
    M2C_FIELD((scratch + M2C_FIELD(p, s32 *, 0x60)), f32 *, 0xC) = 1.0f;
}
'''

EDITS = [("byte & 0xF;", "byte & 0xFF;"), ("byte & 0xF;", "byte & 15;"), ("use(scratch & 0xFF);", "use(scratch);"), ("use(scratch & 0xFF);", "use(scratch & 255);"),
         ("phase * 0x10", "phase * 0x20"), ("phase * 0x10", "phase * 16"), ("pan(p, p);", "pan(p, p); use(&scratch);"), ("s32 pan(", "f32 pan("),
         ("    u8 phase;", "    s32 phase;"), ("    u8 channel;", "    u16 channel;"), ("    s32 scratch;", "    u32 scratch;"), ("    s32 bend;", "    s32 bend, extra;"),
         ("= (channel & 0xFF);", "= (channel & 255);"), ("= (channel & 0xFF);", "= channel & 0xFF;"), ("(pitch + (byte << 7)) - 0x2000", "pitch + foo(1)"),
         ("(pitch + (byte << 7)) - 0x2000", "pitch + scratch"), ("(pitch + (byte << 7)) - 0x2000", "pitch = 1"), ("(pitch + (byte << 7)) - 0x2000", "pitch++"),
         ("(pitch + (byte << 7)) - 0x2000", "phase"), ("bend = ((pitch", "bend = ((pitch"), ("    bend = ", "    bend2 = "), ("    channel = byte", "    channel = phase = byte"),
         ("0x60)), f32", "0x60)), f32"), ("M2C_FIELD((scratch + M2C_FIELD(p, s32 *, 0x60)), f32 *, 0xC)", "p"), ("M2C_FIELD((scratch + M2C_FIELD(p, s32 *, 0x60)), s16 *, 4)", "scratch"),
         ("    use(scratch & 0xFF);\n", "    use(scratch & 0xFF);\n    use(scratch & 0xFF);\n"), ("    phase = ", "    {\n    u8 channel;\n    }\n    phase = "),
         ("void f(", "void g("), ("#define M2C_FIELD", "#define s32 int\n#define M2C_FIELD")]
HEADERS = ["", "", "", "#define u8 unsigned char", "typedef volatile s32 s32;", "#define phase 1"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"narrow_byte_phase_order.variants": args}
