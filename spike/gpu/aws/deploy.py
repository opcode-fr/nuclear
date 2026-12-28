#!/usr/bin/env python3
"""Puts the GPU trial online: one Lambda function, its log, nothing else.

    deploy.py deploy <link file>   # creates or updates; a new private link is written to the file
    deploy.py update               # new template and code, same link
    deploy.py results              # prints the results received, one JSON per line
    deploy.py delete               # removes everything, results included

From the environment: AWS_PROFILE, AWS_REGION, GPU_TRIAL_STACK ("nuclear-gpu-trial" by default),
NUCLEAR_OWNER (value of the `owner` tag, "nuclear" by default)."""
import hashlib, json, os, pathlib, secrets, subprocess, sys, tempfile, zipfile

HERE = pathlib.Path(__file__).resolve().parent
NAME = os.environ.get("GPU_TRIAL_STACK", "nuclear-gpu-trial")
OWNER = os.environ.get("NUCLEAR_OWNER", "nuclear")
if region := os.environ.get("AWS_REGION"):
    os.environ["AWS_DEFAULT_REGION"] = region


def aws(*args):
    r = subprocess.run(["aws", *args, "--output", "json"], capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"aws {args[0]} {args[1]}: {r.stderr.strip()}")
    return json.loads(r.stdout) if r.stdout.strip() else None


def stack(*params):
    subprocess.run(["aws", "cloudformation", "deploy", "--stack-name", NAME, "--template-file", HERE / "trial.yaml", "--no-fail-on-empty-changeset",
                    "--capabilities", "CAPABILITY_NAMED_IAM", "--tags", f"owner={OWNER}", *params], check=True)


def update():
    stack()  # parameters not given keep their value, the link included
    publish()


def publish():
    with tempfile.TemporaryDirectory() as t:
        code = pathlib.Path(t) / "code.zip"
        with zipfile.ZipFile(code, "w", zipfile.ZIP_DEFLATED) as z:
            z.write(HERE / "index.mjs", "index.mjs")
            for f in ("index.html", "style.css", "page.js", "worker.js", "data.js", "cpu.wasm"):
                z.write(HERE.parent / "web" / f, f"site/{f}")
        aws("lambda", "update-function-code", "--function-name", NAME, "--zip-file", f"fileb://{code}")
    aws("lambda", "wait", "function-updated-v2", "--function-name", NAME)


def deploy(link):
    token = secrets.token_urlsafe(16)
    stack("--parameter-overrides", f"Name={NAME}", f"TokenSha256={hashlib.sha256(token.encode()).hexdigest()}")
    publish()
    out = aws("cloudformation", "describe-stacks", "--stack-name", NAME)["Stacks"][0]["Outputs"]
    with open(os.open(link, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
        f.write(f"{out[0]['OutputValue']}{token}/")
    print(f"Online, private link written to {link}")


def results():
    for e in aws("logs", "filter-log-events", "--log-group-name", f"/aws/lambda/{NAME}", "--filter-pattern", "RESULT")["events"]:
        print(json.dumps({"at": e["timestamp"], **json.loads(e["message"].split("RESULT ", 1)[1])}))


def delete():
    aws("cloudformation", "delete-stack", "--stack-name", NAME)
    aws("cloudformation", "wait", "stack-delete-complete", "--stack-name", NAME)


if __name__ == "__main__":
    f = {"deploy": deploy, "update": update, "results": results, "delete": delete}.get(sys.argv[1] if len(sys.argv) > 1 else "")
    if not f:
        raise SystemExit(__doc__)
    f(*sys.argv[2:])
