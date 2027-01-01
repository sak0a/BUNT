# SPDX-License-Identifier: GPL-3.0-or-later
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gather_scene
OLD = "fast-cs/2dc364df5d3278b8.compute.hlsl"
RGB9E5 = ("diffp",)
FAULTS = [
    ("cell above read for the cell below", "probeBuf.Load3(raw_off(probeBase, (row1 + x0) * 12u))", "probeBuf.Load3(raw_off(probeBase, (row0 + x0) * 12u))"),
    ("cells two and three in the other order", "walk_cell(f, q, probeBuf, probeBase, row1 + x0, raw1);\n        walk_cell(f, q, probeBuf, probeBase, row0 + x1, raw2);", "walk_cell(f, q, probeBuf, probeBase, row0 + x1, raw2);\n        walk_cell(f, q, probeBuf, probeBase, row1 + x0, raw1);"),
    ("one layer too many", "layer >= q.layerCap", "layer > q.layerCap"),
    ("a smaller weight behind not seen", "below1 & !(below2 | below3)", "below1 & !below2"),
    ("side cells the wrong way round", "select(side == 0u, curCell.x + stepX, curCell.x)", "select(side != 0u, curCell.x + stepX, curCell.x)"),
    ("one probe's last words from the place before", "min(at + 48u, last)", "min(at + 32u, last)"),
    ("light of the second probe with the first one's weight", "mad(comp1, topWeight[1], shAcc)", "mad(comp1, topWeight[0], shAcc)"),
    ("a small share of the second level dropped", "if (mipFrac != 0.0f)", "if (mipFrac > 0.02f)"),
    ("a share of the second level under 0.00001 dropped", "if (mipFrac != 0.0f)", "if (mipFrac > 0.00001f)"),
    ("a small weight of the sky dropped", "if (skyGain != 0.0f)", "if (skyGain > 0.002f)"),
    ("depth kept though the row differs", "any(fullPix != pix)", "all(fullPix != pix)"),
    ("tile mask over sky", "        if (!doClear)\n        {\n            Texture2D<float4> tileMaskTex", "        if (true)\n        {\n            Texture2D<float4> tileMaskTex"),
]
def scenes(): yield from gather_scene.all_scenes(0)
def more(): yield from gather_scene.street_sample(0)
