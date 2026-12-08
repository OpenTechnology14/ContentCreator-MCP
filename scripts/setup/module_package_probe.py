"""Fixed read-only package/version probe shared by Python doctor and native feature setup.

Receives repository-owned declarations on stdin, runs in the selected managed environment
with -I, and reports dependency evidence only. It never installs packages or imports modules.
"""
import json
import sys
from importlib.metadata import PackageNotFoundError, version

from pip._vendor.packaging.requirements import Requirement

assert sys.version_info >= (3, 11)
results = []
for declaration in json.load(sys.stdin):
    requirement = Requirement(declaration)
    applies = not requirement.marker or requirement.marker.evaluate()
    try:
        installed = version(requirement.name) if applies else None
    except PackageNotFoundError:
        installed = None
    results.append({
        "declaration": declaration,
        "package": requirement.name,
        "applies": bool(applies),
        "version": installed,
        "matches": not applies or (installed is not None and installed in requirement.specifier),
    })
sys.stdout.write(json.dumps(results) + "\n")
