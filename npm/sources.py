"""Collect exact transitive sources and runtime notices for a native build."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib

ROOT = Path(__file__).resolve().parent.parent


def run(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8").strip()


def collect(stage, target):
    metadata = json.loads(run("cargo", "metadata", "--locked", "--offline",
                              "--format-version=1", "--filter-platform", target))
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    packages = {p["id"]: p for p in metadata["packages"]}
    queue = [next(key for key, p in packages.items() if p["name"] == "mgl-cli")]
    included = set()
    while queue:
        key = queue.pop()
        if key in included:
            continue
        included.add(key)
        for dep in nodes[key]["deps"]:
            if any(item["kind"] != "dev" for item in dep["dep_kinds"]):
                queue.append(dep["pkg"])
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    hashes = {(p["name"], p["version"]): p["checksum"]
              for p in lock["package"] if "checksum" in p}
    lines = ["Maglev CLI dependencies for " + target + " (including build tools and workspace feature overlap).",
             "See NOTICE for modifications and source locations.", run("rustc", "-Vv")]
    if target.endswith("-msvc"):
        lines.extend(["Windows build with the Microsoft Visual C++ runtime linked into the executable.",
                      "Microsoft Corporation retains its rights to the compiler runtime.",
                      "https://visualstudio.microsoft.com/license-terms/"])
    elif target.endswith("-darwin"):
        lines.append("macOS system frameworks and libraries are supplied by the OS.")
    rust = Path(run("rustc", "--print", "sysroot")) / "share/doc/rust"
    if not (rust / "licenses/Apache-2.0.txt").exists():
        raise RuntimeError("Missing Rust toolchain license files")
    with tarfile.open(stage / "dependencies.tar", "w") as archive:
        archive.add(rust / "COPYRIGHT-library.html", "rust/COPYRIGHT-library.html")
        archive.add(rust / "licenses", "rust/licenses")
        for key in sorted(included):
            pkg = packages[key]
            name, version = pkg["name"], pkg["version"]
            folder = Path(pkg["manifest_path"]).parent
            lines.extend(["", f"---- {name} {version} ----", pkg["license"] or "See source",
                          ", ".join(pkg["authors"])])
            if pkg["source"]:
                # Cargo expands each crates.io archive under registry/src/<index>.
                filename = f"{name}-{version}.crate"
                crate = folder.parents[2] / "cache" / folder.parent.name / filename
                digest = hashlib.sha256(crate.read_bytes()).hexdigest()
                if digest != hashes[name, version]:
                    raise ValueError("Incorrect Cargo.lock checksum for " + filename)
                archive.add(crate, "crates/" + filename)
                lines.extend([f"https://crates.io/crates/{name}/{version}", digest])
            for path in sorted(folder.rglob("*")):
                if (path.is_file() and re.match(
                        r"^(license|licence|notice|copyright|copying|unlicense)([-_.]|$)",
                        path.name, re.I)):
                    lines.extend(["", path.relative_to(folder).as_posix(),
                                  path.read_text(encoding="utf-8")])
    for path in sorted((ROOT / "npm/licenses").iterdir()):
        if path.name.startswith("musl") and not target.endswith("-musl"):
            continue
        lines.extend(["", path.name, path.read_text(encoding="utf-8")])
    (stage / "THIRD_PARTY.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("Collected", len(included), "packages for", target)


if __name__ == "__main__":
    collect(Path(sys.argv[1]), sys.argv[2])
