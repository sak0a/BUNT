# SPDX-License-Identifier: GPL-3.0-or-later
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gather_scene, importlib
OLD = "fast-cs/940c2635dc1312f4.compute.hlsl"
RGB9E5 = ("diffp",)
FAULTS = importlib.import_module("2dc364df5d3278b8").FAULTS + [
    ("back light of the third probe from the second", "min(asuint(topIdx.z), BUF_MAX_INDEX)", "min(asuint(topIdx.y), BUF_MAX_INDEX)"),
    ("back light without the last weight", "transWSum += topWeight.w;", ""),
    ("back light of the chosen probe lost", "if (transWSum == 0.0f)", "if (transWSum < 0.0f)"),
]
def scenes(): yield from gather_scene.all_scenes(1)
def more(): yield from gather_scene.street_sample(1)
