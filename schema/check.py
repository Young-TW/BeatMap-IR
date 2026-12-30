"""Check the fixtures against the JSON Schema. Needs the jsonschema package."""
import json
import sys
from pathlib import Path

from jsonschema import Draft202012Validator

root = Path(__file__).resolve().parent.parent
schema = json.loads((root / "schema/bmir-v1.schema.json").read_text(encoding="utf-8"))
Draft202012Validator.check_schema(schema)
validator = Draft202012Validator(schema)
failed = False
for directory, expected in [("valid", True), ("invalid/semantic", True), ("invalid/schema", False)]:
    paths = sorted((root / "fixtures/core" / directory).rglob("*.bmir"))
    for path in paths:
        errors = list(validator.iter_errors(json.loads(path.read_text(encoding="utf-8"))))
        if (not errors) != expected:
            failed = True
            print(f"{path.relative_to(root)}: {errors[:1] or 'unexpectedly accepted'}")
    print(f"{directory}: {len(paths)} files checked")
sys.exit(failed)
