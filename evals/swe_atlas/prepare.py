"""Écrit les 124 questions de SWE-Atlas-QnA-AA en tâches Harbor, comme Artificial Analysis les pose :
la question seule, dans l'image du dépôt remis au commit fixé.

    uv run --with pyarrow python -I prepare.py test.parquet SWE-Atlas/data/qa SORTIE

- test.parquet : https://huggingface.co/datasets/ArtificialAnalysis/SWE-Atlas-QnA-AA
- SWE-Atlas : https://github.com/scaleapi/SWE-Atlas, pour les ressources et la durée de chaque tâche

Les critères de notation restent hors des tâches : l'agent ne doit pas pouvoir les lire.
"""
import json
import os
import pathlib
import re
import sys
import tomllib

import pyarrow.parquet

source, scale, out = map(pathlib.Path, sys.argv[1:])
for row in pyarrow.parquet.read_table(source).to_pylist():
    assert re.fullmatch(r"[0-9a-f]{24}", row["task_id"]) and re.fullmatch(r"[0-9a-f]{40}", row["repository_base_commit"]), row["task_id"]
    assert re.fullmatch(r"ghcr\.io/scaleapi/[\w./:-]+", row["docker_image"]), row["docker_image"]
    name = f"qa-{row['task_id']}"
    asked = tomllib.loads((scale / name / "task.toml").read_text())
    task = out / name
    (task / "environment").mkdir(parents=True, exist_ok=True)
    (task / "tests").mkdir(exist_ok=True)
    (task / "instruction.md").write_text(row["prompt"])
    # La note se fait à part, une fois les réponses gardées.
    (task / "tests/test.sh").write_text("#!/bin/bash\nexit 1\n")
    (task / "environment/Dockerfile").write_text(
        f"FROM {row['docker_image']}\nWORKDIR /app\nRUN git config --global --add safe.directory /app && git restore . "
        f"&& git reset --hard {row['repository_base_commit']} && git clean -fdq\n"
        # L'image démarre bash : sans ceci, la commande de Harbor lui serait passée comme un script.
        "ENTRYPOINT []\n")
    needs = asked["environment"]
    (task / "task.toml").write_text(f"""schema_version = "1.1"

[task]
name = "swe-atlas/{name}"

[metadata]
category = {json.dumps(row["category"])}
language = {json.dumps(row["language"])}
repository = {json.dumps(row["repository_url"])}

[agent]
timeout_sec = {asked["agent"]["timeout_sec"]}

[verifier]
timeout_sec = 60.0

[environment]
build_timeout_sec = 1800.0
cpus = {min(needs["cpus"], os.cpu_count())}
memory_mb = {needs["memory_mb"]}
storage_mb = {needs["storage_mb"]}
allow_internet = true
""")
print(len(list(out.glob("qa-*"))), "tâches")
