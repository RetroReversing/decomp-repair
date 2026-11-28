"""Share coordinate temporaries with a real masked record index on 32-bit MIPS.

Two separately staged coordinate addresses can share a base and pointer local.
In a measured-call branch the pointer-sized local can also hold the masked
record index actually used after the measurement. This combination changed a
linked diagnostic from 20 to exact. The pointer/integer casts and staging are
matching scaffolding; each assigned value feeds an original read.
"""
import re

from . import integer_abi
from .csource import _blank
from .integer_repair_support import IDENT, edit, split_args, view
from .paired_coordinate_address import _byte_record_index, _definitions
from .pattern_repairs import close
from .pointer_pair_repairs import pure, qualified_types
from .reuse_measured_index import _inside_loop

FAMILY = 'shared_coordinate_index'


def variants(source, name, header='', flags=None):
    flags = flags.split() if isinstance(flags, str) else list(flags or ())
    if '-mgp32' not in flags or any(f.startswith(('-D', '-include', '-imacros', '-Wp,', '-Xpreprocessor', '@', '-mgp64')) or (f.startswith('-mabi') and f not in ('-mabi=32', '-mabi=o32')) for f in flags):
        return []
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    if (re.search(r'(?m)^\s*#\s*(?:include|import|if|ifdef|ifndef|elif|else|endif|undef)\b|\b(?:volatile|_Atomic|asm|__asm__|goto|setjmp|longjmp)\b', clean)
            or re.search(r'(?m)^\s*#\s*(?:include|import)\b', _blank(header))
            or {'u8', 'u16', 'u32', 's32'} & qualified_types(context)
            or any(integer_abi.scalar(t, context, 'mips') != expected for t, expected in (('u8', (8, False)), ('u16', (16, False)), ('u32', (32, False)), ('s32', (32, True))))):
        return []
    part = view(source, name)
    if not part:
        return []
    macros = _definitions(context)
    if {'u8', 'u16', 'u32', 's32'} & macros.keys():
        return []
    active = clean[clean.rfind('}', 0, part.opening) + 1:part.end]
    pat = re.compile(r'\{\s*u32\s+(?P<off>__repair_coord_offset(?P<suf>_\d+|))\s*,\s*(?P<base>__repair_coord_base(?P=suf))\s*;\s*u16\s*\*\s*(?P<ptr>__repair_coord_y(?P=suf))\s*;')
    blocks = []
    for m in pat.finditer(clean, part.opening, part.end):
        end = close(clean, m.start(), '{', '}')
        if not end or _inside_loop(clean, part.opening, m.start()):
            continue
        body = clean[m.end():end]
        if ({m['off'], m['base'], m['ptr']} & macros.keys() or re.search(rf'&\s*\(*\s*(?:{m["base"]}|{m["ptr"]})\b', body)
                or len(re.findall(rf'\b{m["base"]}\b', body)) != 3 or len(re.findall(rf'\b{m["ptr"]}\b', body)) != 2):
            continue
        if not re.search(rf'\b{m["base"]}\s*=\s*\(u32\)\s*{IDENT}\s*;', body) or not re.search(rf'\b{m["ptr"]}\s*=\s*\(u16\s*\*\)\s*\(\s*{m["base"]}\s*\+\s*{m["off"]}\s*\)', body):
            continue
        blocks.append((m, end))
    if len(blocks) < 2:
        return []
    calls = re.compile(rf'(?P<draw>{IDENT})\s*\(\s*(?P<first>{IDENT})\s*,\s*(?P<measure>{IDENT})\s*\((?P<margs>[^(){{}};]+)\)\s*,\s*(?P<table>{IDENT})\s*\[\s*\(\s*(?P<var>{IDENT})\s*=\s*(?P<macro>{IDENT})\s*\.\s*(?P<field>{IDENT})\s*,\s*(?P=var)\s*\)\s*\]\s*\[\s*1\s*\]')
    result = []
    for call in calls.finditer(clean, part.opening, part.end):
        if _inside_loop(clean, part.opening, call.start()) or call['draw'] in macros or call['measure'] in macros:
            continue
        if not _byte_record_index(call['macro'] + '.' + call['field'], clean, _blank(header), macros, active):
            continue
        obj = re.fullmatch(rf'\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*', macros[call['macro']][1], re.I)
        if not obj:
            continue
        opening = clean.find('(', call.start('draw'))
        finish = close(clean, opening, '(', ')')
        if not finish or not re.match(r'\s*;', clean[finish:]):
            continue
        args = split_args(clean[opening + 1:finish - 1])
        if len(args) < 3 or not re.search(rf'\bs32\s+{re.escape(call["measure"])}\s*\([^;{{}}]*\)\s*;', context):
            continue
        argtext = clean[opening + 1:finish - 1]
        yarg = argtext[args[2][0]:args[2][1]]
        yarg = re.sub(rf'\(\s*{call["var"]}\s*=\s*{call["macro"]}\s*\.\s*{call["field"]}\s*,\s*{call["var"]}\s*\)', '0', yarg, count=1)
        if not pure(yarg, macros) or re.search(rf'\b{re.escape(call["var"])}\b', yarg):
            continue
        if (any(re.search(rf'\b{re.escape(call["var"])}\b', argtext[a:b]) for a, b in [args[0], *args[3:]])
                or re.search(rf'\b{re.escape(call["var"])}\b', call['margs'])
                or not all(pure(argtext[a:b], macros) for a, b in [args[0], *args[3:]])
                or not all(pure(call['margs'][a:b], macros) for a, b in split_args(call['margs']))):
            continue
        for start in range(len(blocks) - 1):
            (one, end1), (two, end2) = list(blocks[start:start + 2])
            if not (end1 <= call.start() and finish <= two.start()):
                continue
            names = ['__repair_shared_y', '__repair_shared_base', '__repair_width', '__repair_yval']
            if any(re.search(rf'\b{n}\b', context) for n in names):
                continue
            ptr, base, width, yval = names
            edits = [(part.opening + 1, part.opening + 1, f'\n    u16 *{ptr};\n    u32 {base};')]
            for m, end in ((one, end1), (two, end2)):
                block = source[m.start():end]
                block = re.sub(rf'\bu32\s+{m["off"]}\s*,\s*{m["base"]}\s*;', f'u32 {m["off"]};', block, count=1)
                block = re.sub(rf'\bu16\s*\*\s*{m["ptr"]}\s*;', '', block, count=1)
                block = re.sub(rf'\b{m["base"]}\b', base, block)
                block = re.sub(rf'\b{m["ptr"]}\b', ptr, block)
                edits.append((m.start(), end, block))
            a0, a1, a2 = args[:3]
            measured = source[opening + 1 + a1[0]:opening + 1 + a1[1]]
            yexpr = source[opening + 1 + a2[0]:opening + 1 + a2[1]]
            yexpr = re.sub(rf'\b{call["macro"]}\s*\.\s*{call["field"]}\b', f'{obj[1]}[(u32){ptr}].{call["field"]}', yexpr, count=1)
            calltext = source[call.start():finish]
            replacements = [(opening + 1 + a1[0] - call.start(), opening + 1 + a1[1] - call.start(), width), (opening + 1 + a2[0] - call.start(), opening + 1 + a2[1] - call.start(), yval)]
            calltext = edit(calltext, replacements)
            staged = f'{{ s32 {width}, {yval}; {width} = {measured}; {ptr} = (u16 *)({obj[2]} & 0xffff); {yval} = {yexpr}; {calltext}; }}'
            semi = re.match(r'\s*;', clean[finish:]).end()
            edits.append((call.start(), finish + semi, staged))
            result.append((FAMILY, edit(source, edits)))
    return result


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'), 'archs': ('mips',)}
