"""Recognize BUNT's single-sample kill_by_quad_mask in a bound PS dump."""
import re
import subprocess
import tempfile
from pathlib import Path


def require(test, reason):
    if not test:
        raise ValueError(reason)


def inspect(text):
    """Trace the first discard through the actual SSA edges back to PS b0, space 0."""
    ident = re.search(r'!llvm\.ident = !\{!(\d+)\}', text)
    require(ident and f'\n!{ident[1]} = !{{!"jaxe"}}' in text, 'unknown shader producer')
    _, sep, tail = text.partition('define void @main() {')
    require(sep and '\n}' in tail, 'unsupported entry')
    body = tail.partition('\n}')[0]
    kills = re.findall(r'call void @dx\.op\.discard\(i32 82, i1 (%\d+)\)', body)
    require(kills, 'no recognized entry discard')
    prefix = body.partition('call void @dx.op.discard')[0]
    require(not re.search(r'^\s*(br|switch|ret|unreachable)\b|@dx\.op\.storeOutput', prefix, re.M),
            'discard outside straight-line entry')
    definitions = {}
    for line in prefix.splitlines():
        lhs, eq, rhs = line.partition(';')[0].strip().partition(' = ')
        if eq:
            definitions[lhs] = rhs

    def trace(name, regex):
        m = re.fullmatch(regex, definitions.get(name, ''))
        require(m, 'unrecognized mask operand')
        return m.groups()

    (keep,) = trace(kills[0], r'icmp eq i32 (%\d+), 0')
    (shifted,) = trace(keep, r'and i32 (%\d+), 1')
    word, bit = trace(shifted, r'lshr i32 (%\d+), (%\d+)')
    x, twice_y = trace(bit, r'or i32 (%\d+), (%\d+)')
    (y,) = trace(twice_y, r'shl i32 (%\d+), 1')
    pos = re.findall(r'!\{i32 (\d+), !"SV_Position", i8 9, i8 3,', text)
    require(len(pos) == 1, 'ambiguous position')
    for column, parity in enumerate((x, y)):
        (whole,) = trace(parity, r'and i32 (%\d+), 1')
        (coord,) = trace(whole, r'fptoui float (%\d+) to i32')
        element, lane = trace(coord, r'call float @dx\.op\.loadInput\.f32\(i32 4, i32 (\d+), '
                                     r'i32 0, i8 ([01]), i32 undef\)')
        require(element == pos[0] and int(lane) == column, 'wrong parity input')

    vector, component = trace(word, r'extractvalue %dx\.types\.CBufRet\.i32 (%\d+), ([0-3])')
    handle, row = trace(vector, r'call %dx\.types\.CBufRet\.i32 @dx\.op\.cbufferLoadLegacy\.i32'
                                r'\(i32 59, %dx\.types\.Handle (%\d+), i32 (\d+)\)')
    binding, size = trace(handle, r'call %dx\.types\.Handle @dx\.op\.annotateHandle\(i32 216, '
                                  r'%dx\.types\.Handle (%\d+), %dx\.types\.ResourceProperties '
                                  r'\{ i32 13, i32 (\d+) \}\)')
    trace(binding, r'call %dx\.types\.Handle @dx\.op\.createHandleFromBinding\(i32 217, '
                   r'%dx\.types\.ResBind \{ i32 0, i32 0, i32 0, i8 2 \}, i32 0, i1 false\)')
    offset = 4*int(row) + int(component)
    require(offset < 64 and 4*offset+4 <= int(size), 'mask out of bounds')
    blockers = []
    if body.count('@dx.op.discard') != 1:
        blockers.append('additional discard')
    if any(int(v) & 8 for v in re.findall(r'!\{i32 0, i64 (\d+)', text)):
        blockers.append('already early')
    if re.search(r'@dx\.op\.(?:atomic|bufferStore|rawBufferStore|textureStore|textureStoreSample|'
                 r'bufferUpdateCounter|barrier|wave|quad|isHelperLane|deriv)', body, re.I):
        blockers.append('possible side effect or lane dependency')
    return offset, blockers


def disassemble(code, dxc, work):
    # Only for a trusted private capture. Do not retain shader bytes or IR in the report.
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        shader = Path(tmp)/'pixel.dxil'
        shader.write_bytes(code)
        return subprocess.check_output([str(dxc), '-dumpbin', str(shader)], timeout=20,
                                       universal_newlines=True, errors='replace', stderr=subprocess.DEVNULL)
