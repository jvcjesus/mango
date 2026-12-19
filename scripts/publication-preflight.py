#!/usr/bin/env python3
"""Read-only check for the shared Mango publisher. Never print Docker or API payloads."""
import argparse
import json
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
DEFAULT = HERE.parents[1] / "compose.yml"
ROUTE = json.loads((HERE / "publication-route.json").read_text())


def require(ok, message):
    if not ok:
        raise ValueError(message)


def docker(label, *args, stdin=None):
    try:
        result = subprocess.run(["docker", *args], text=True, capture_output=True,
                                timeout=20, input=stdin, check=True)
    except (OSError, subprocess.SubprocessError):
        raise ValueError(label) from None
    return result.stdout.strip()


def mounts(entries, label, expected):
    for target, (source, writable) in expected.items():
        matches = [m for m in entries if m.get("target") == target]
        require(len(matches) == 1, f"{label} requires one mount at {target}")
        m = matches[0]
        require(m.get("type") == "bind" and m.get("source") == source,
                f"{label} has the wrong bind source for {target}")
        require(m.get("read_only", False) is (not writable),
                f"{label} has the wrong access mode for {target}")
        if source in (ROUTE["english"], ROUTE["chinese"]):
            require(not m.get("bind", {}).get("selinux"),
                    f"{label} must not relabel shared media at {target}")
            require(not any(x.get("source") == source and x["target"] != target for x in entries),
                    f"{label} exposes a second mapping for {target}")
            require(not any(x["target"].startswith(target + "/") for x in entries),
                    f"{label} has a nested mount hiding content under {target}")


def mango_mounts():
    return {
        "/data": (ROUTE["data"], True),
        ROUTE["destination"]: (ROUTE["english"], True),
        "/data/local/Chinese": (ROUTE["chinese"], False),
    }


def environment(env, label):
    require("MANGO_ISOLATED_PUBLICATION" not in env, f"{label} sets the isolation flag")
    require(env.get("MANGO_DATA", "/data") == "/data", f"{label} redirects Mango data")


def candidate(service):
    require(service.get("container_name") == ROUTE["mango"], "Wrong Compose service")
    require(not service.get("volumes_from") and not service.get("user") and
            not service.get("group_add"), "Unexpected mount or user override")
    environment(service.get("environment", {}), "Compose")
    mounts(service["volumes"], "Compose", mango_mounts())
    require(not any(m["target"].startswith("/data/mango.db") for m in service["volumes"]),
            "Database is hidden by a separate mount")
    require(bool(service.get("image")), "Missing candidate image")


def running(name, expected):
    info = json.loads(docker("Cannot inspect " + name, "inspect", name))[0]
    require(info["State"]["Running"], name + " is stopped")
    mounts([dict(type=m["Type"], source=m["Source"], target=m["Destination"],
                 read_only=not m["RW"]) for m in info["Mounts"]], name, expected)
    return info


def check(compose):
    model = json.loads(docker("Cannot resolve Compose configuration", "compose", "-f",
                              str(compose), "config", "--format", "json"))
    service = model["services"]["mango"]
    candidate(service)
    mango, komga = ROUTE["mango"], ROUTE["komga"]
    live = running(mango, mango_mounts())
    require(not any(m["Destination"].startswith("/data/mango.db") for m in live["Mounts"]),
            "Running Mango uses a separate database mount")
    environment(dict(x.split("=", 1) for x in live["Config"]["Env"]), "Running Mango")
    running(komga, {ROUTE["reader_root"]: (ROUTE["english"], True)})
    # The candidate has no media mounts, credentials or network access.
    identity = 'id -u && id -g && test "$MANGO_DATA" = /data && test -z "${MANGO_ISOLATED_PUBLICATION+x}"'
    current = docker("Cannot check Mango identity", "exec", mango, "sh", "-ec", identity)
    proposed = docker("Check local image, data directory and isolation flag",
                      "run", "--rm", "--pull=never", "--network=none", "--read-only",
                      "--cap-drop=ALL", "--entrypoint", "sh", service["image"], "-ec", identity)
    require(current == proposed == "10001\n999", "Mango runtime UID or GID changed")
    print("PASS  Compose, running mounts and candidate identity")

    def directory(name, path, mode):
        return docker(f"{name} requires {mode} and traversal access to {path}",
                      "exec", name, "sh", "-ec",
                      'test -d "$1" && test -x "$1" && test -r "$1" && test "$2" "$1" && stat -c %d:%i "$1"',
                      "check", path, mode)

    writer = directory(mango, ROUTE["destination"], "-w")
    reader = directory(komga, ROUTE["reader_root"], "-r")
    require(writer and writer == reader, "Mango and Komga see different directories")
    print("PASS  English folder identity, Mango write access and Komga read access")
    # Read SQLite as Mango's UID. The API key stays inside this short-lived process.
    result = docker("Cannot run the read-only Node 22 database probe",
                    "run", "--rm", "-i", "--pull=never", "--read-only", "--cap-drop=ALL",
                    "--user", "10001:999", "--network", "container:" + mango,
                    "--security-opt", "label=disable", "--mount",
                    "type=bind,src=" + ROUTE["data"] + ",dst=/data,readonly",
                    "node:22", "node", "--no-warnings", "-", json.dumps(ROUTE),
                    stdin=(HERE / "publication-probe.cjs").read_text())
    require(result == "ok", "Check " + (result if result in (
        "database settings", "publication destination", "Komga endpoint", "Komga authentication",
        "Komga connectivity", "Komga library ID, root and availability") else "database probe"))
    print("PASS  Publication settings and authenticated Komga library alignment")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compose", type=Path, default=DEFAULT)
    try:
        check(parser.parse_args().compose.resolve())
    except ValueError as error:
        sys.exit("BLOCKED  " + str(error))
    except (KeyError, TypeError, IndexError, OSError):
        sys.exit("BLOCKED  Unexpected deployment configuration or missing probe")
