"""python3 -B run_demo.py : prints the derived tables and writes examples/ (all synthetic)."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from benchproto import demo

demo.main(Path(__file__).resolve().parent / "examples")
