#!/usr/bin/env python3
"""Deploys the π demonstrator (serverless) to an AWS account.

    python3 demo/deploy.py deploy <tier>        # build, deploy, publish the page
    python3 demo/deploy.py invite <name> <days> # prints an invitation link
    python3 demo/deploy.py delete               # removes everything but the key of the source

The key of the source lives in SSM (SecureString), created by the first deployment; it is
read only to sign a work order or an invitation, and goes through the environment.

Settings, from the environment or from demo/local.env (KEY=value lines, not in git):
AWS_PROFILE, AWS_REGION, NUCLEAR_STACK (name of the stacks and of their resources,
"nuclear-pi" by default), NUCLEAR_BUCKET_STACK ("<NUCLEAR_STACK>-bucket" by default),
NUCLEAR_OWNER (value of the `owner` tag, "nuclear" by default).
"""
import hashlib
import json
import mimetypes
import os
import subprocess
import sys
import tempfile
import zipfile

import build

HERE = build.HERE
LOCAL = os.path.join(HERE, "local.env")
if os.path.exists(LOCAL):
    for line in open(LOCAL):
        if "=" in line and not line.startswith("#"):
            os.environ.setdefault(*line.strip().split("=", 1))
if region := os.environ.get("AWS_REGION"):
    os.environ["AWS_DEFAULT_REGION"] = region
PI = os.environ.get("NUCLEAR_STACK", "nuclear-pi")
BUCKET, KEY = os.environ.get("NUCLEAR_BUCKET_STACK", f"{PI}-bucket"), f"/{PI}/source"
OWNER = os.environ.get("NUCLEAR_OWNER", "nuclear")
TYPES = {".js": "text/javascript", ".wasm": "application/wasm", ".bin": "application/octet-stream", ".json": "application/json", ".mp3": "audio/mpeg"}


def aws(*args, **kw):
    r = subprocess.run(["aws", *args, "--output", "json"], capture_output=True, text=True, **kw)
    if r.returncode:
        raise SystemExit(f"aws {args[0]} {args[1]}: {r.stderr.strip()}")
    return json.loads(r.stdout) if r.stdout.strip() else None


def stack(name, file, *params):
    subprocess.run(["aws", "cloudformation", "deploy", "--stack-name", name, "--template-file", os.path.join(HERE, "aws", file),
                    "--capabilities", "CAPABILITY_NAMED_IAM", "--no-fail-on-empty-changeset", "--tags", f"owner={OWNER}",
                    *(["--parameter-overrides", *params] if params else [])], check=True)
    return outputs(name)


def outputs(name):
    s = aws("cloudformation", "describe-stacks", "--stack-name", name)["Stacks"][0]
    return {o["OutputKey"]: o["OutputValue"] for o in s.get("Outputs", [])}


def read_key(create=False):
    if create and not aws("ssm", "describe-parameters", "--parameter-filters", f"Key=Name,Values={KEY}")["Parameters"]:
        with tempfile.TemporaryDirectory() as t:
            f = os.path.join(t, "seed")
            build.source("key", f)
            aws("ssm", "put-parameter", "--name", KEY, "--type", "SecureString", "--value", f"file://{f}",
                "--tags", f"Key=owner,Value={OWNER}")
    os.environ["NUCLEAR_SOURCE"] = aws("ssm", "get-parameter", "--name", KEY, "--with-decryption")["Parameter"]["Value"]


def deploy(tier):
    read_key(create=True)
    bucket = stack(BUCKET, "bucket.yaml", f"Name={PI}")["Bucket"]
    with tempfile.TemporaryDirectory() as tmp:
        site = os.path.join(tmp, "site")
        config = build.site(site, tier)
        code = os.path.join(tmp, "code.zip")
        with zipfile.ZipFile(code, "w", zipfile.ZIP_DEFLATED) as z:
            for f in ("index.mjs", "directory.mjs"):
                z.writestr(zipfile.ZipInfo(f, (2026, 1, 1, 0, 0, 0)), open(os.path.join(HERE, "directory", f)).read())
        key = f"code/{hashlib.sha256(open(code, 'rb').read()).hexdigest()[:16]}.zip"
        aws("s3api", "put-object", "--bucket", bucket, "--key", key, "--body", code)
        csp = json.load(open(os.path.join(HERE, "directory", "headers.json")))["csp"]
        s = stack(PI, "pi.yaml", f"Name={PI}", f"Owner={OWNER}", f"Bucket={bucket}", f"Code={key}", f"Source={config['source']}",
                 f"Reactions={config['reaction']}", f"Csp={csp}")
        for f in sorted(os.listdir(site)):
            t = TYPES.get(os.path.splitext(f)[1]) or mimetypes.guess_type(f)[0]
            aws("s3api", "put-object", "--bucket", bucket, "--key", f"site/{f}", "--body", os.path.join(site, f),
                "--content-type", t + ("; charset=utf-8" if t.startswith("text/") else ""), "--cache-control", "no-cache")  # revalidated: never a page and a work order from two versions
        i = aws("cloudfront", "create-invalidation", "--distribution-id", s["Distribution"], "--paths", "/*")["Invalidation"]["Id"]
        subprocess.run(["aws", "cloudfront", "wait", "invalidation-completed", "--distribution-id", s["Distribution"], "--id", i], check=True)
    print("URL", s["Url"])


def invite(name, days):
    read_key()
    print(f"{outputs(PI)['Url']}/#{build.source('invite', name, days).strip()}")


def delete():
    bucket = outputs(BUCKET)["Bucket"]
    subprocess.run(["aws", "s3", "rm", f"s3://{bucket}", "--recursive", "--quiet"], check=True)
    for p in (PI, BUCKET):
        aws("cloudformation", "delete-stack", "--stack-name", p)
        subprocess.run(["aws", "cloudformation", "wait", "stack-delete-complete", "--stack-name", p], check=True)


if __name__ == "__main__":
    f = {"deploy": deploy, "invite": invite, "delete": delete}.get(sys.argv[1] if len(sys.argv) > 1 else "")
    if not f:
        raise SystemExit(__doc__)
    f(*sys.argv[2:])
