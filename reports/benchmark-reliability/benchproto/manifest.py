"""The minimal run manifest and a dependency-free check of it. Written before launch,
completed after the run, never edited to make a comparison pass."""
import json
from pathlib import Path

SCHEMA = json.loads((Path(__file__).parent.parent / "run-manifest.schema.json").read_text())


def _check(value, schema, at, errors):
    kinds = {"object": dict, "array": list, "string": str, "integer": int, "number": (int, float),
             "boolean": bool, "null": type(None)}
    want = schema.get("type")
    if want:
        names = want if isinstance(want, list) else [want]
        ok = any(isinstance(value, kinds[n]) and not (n in ("integer", "number") and isinstance(value, bool))
                 for n in names)
        if not ok:
            errors.append(f"{at}: expected {want}")
            return
    if "enum" in schema and value not in schema["enum"]:
        errors.append(f"{at}: {value!r} is not one of {schema['enum']}")
    if "pattern" in schema and isinstance(value, str):
        import re
        if not re.fullmatch(schema["pattern"], value):
            errors.append(f"{at}: does not match {schema['pattern']}")
    if isinstance(value, dict):
        for key in schema.get("required", []):
            if key not in value:
                errors.append(f"{at}: missing {key}")
        for key, sub in schema.get("properties", {}).items():
            if key in value:
                _check(value[key], sub, f"{at}.{key}", errors)
        if schema.get("additionalProperties") is False:
            for key in value:
                if key not in schema.get("properties", {}):
                    errors.append(f"{at}: unexpected {key}")
    if isinstance(value, list) and "items" in schema:
        for i, item in enumerate(value):
            _check(item, schema["items"], f"{at}[{i}]", errors)


def problems(manifest):
    errors = []
    _check(manifest, SCHEMA, "manifest", errors)
    if not errors:
        if manifest["mode"] == "background" and manifest["verdict"].get("promotable_to_scoring"):
            errors.append("manifest: a background run can never be promotable")
        if manifest["verdict"]["status"] != "scored" and not manifest["verdict"]["reasons"]:
            errors.append("manifest: a run that is not scored needs its reasons")
    return errors
