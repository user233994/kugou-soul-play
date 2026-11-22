"""Export a fresh, privacy-reviewed source snapshot without changing runtime code.

Standard-library only. Does not build, launch the player, use the network or Git.
Existing destinations/archives are never recursively deleted or overwritten.
"""
from __future__ import annotations

import argparse
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tomllib
import xml.etree.ElementTree as ET
import zipfile

EXCLUDED_DIRS = {
    "bin", "obj", "target", "node_modules", ".git", ".build-tools",
    "release", "data", ".vs", ".idea", "__pycache__", ".pytest_cache",
}
EXCLUDED_SUFFIXES = {
    ".pyc", ".pdb", ".log", ".binlog", ".tmp", ".suo", ".user",
    ".userprefs", ".rsuser", ".db", ".sqlite", ".sqlite3",
}
ROOT_FILES = (
    "README.md", "README-ZH.md", "CREDITS.md", "LICENSE.md", "CHANGELOG.md",
    ".gitignore", ".gitattributes",
)
PROBES = (
    "FmStrategyProbe", "PortableDefaultsProbe", "SettingsBackProbe",
    "SeekControllerProbe", "SeekUiProbe",
)
VERIFICATION_DOCS = (
    "README.md", "FM-STRATEGIES-USAGE.md", "FM-STRATEGIES-AUDIT.md",
    "LARGE-BUFFER-USAGE.md", "LARGE-BUFFER-AUDIT.md", "SEEK-RESPONSIVE-AUDIT.md",
)
OPTIONAL_UPSTREAM_PAYLOADS = (
    "KugouMusic.NET/.github/",
    "Soul-engine/r8brain-free-src-master/DLL/Win32/",
    "Soul-engine/r8brain-free-src-master/DLL/Win64/",
    "Soul-engine/r8brain-free-src-master/bench/Win64/",
)
TEXT_SUFFIXES = {
    ".md", ".txt", ".cs", ".csproj", ".axaml", ".rs", ".toml", ".lock",
    ".py", ".ps1", ".json", ".cpp", ".cppm", ".c", ".h", ".props",
    ".yml", ".yaml", ".patch", ".svg", ".ts", ".js", ".cjs", ".sql",
    ".cmake", ".in", ".sh", ".bat", ".http",
}
RUNTIME_SUFFIXES = {
    ".cs", ".csproj", ".axaml", ".rs", ".toml", ".lock", ".cpp", ".cppm",
    ".c", ".h", ".props", ".sql", ".dll", ".exe", ".so", ".dylib",
    ".lib", ".bin", ".png", ".ico", ".wasm",
}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def excluded(relative: str) -> bool:
    p = Path(relative)
    if any(part.lower() in EXCLUDED_DIRS for part in p.parts):
        return True
    if p.suffix.lower() in EXCLUDED_SUFFIXES:
        return True
    if any(relative.startswith(prefix) for prefix in OPTIONAL_UPSTREAM_PAYLOADS):
        return True
    if relative.startswith("Soul-engine/r8brain-free-src-master/bench/") and p.suffix.lower() == ".wav":
        return True
    return p.name.lower().startswith((".env", "cookies", "credentials"))


def source_files(root: Path) -> list[tuple[str, Path]]:
    """Explicit allowlist for top-level docs, full runtime trees and safe probes."""
    root = root.resolve()
    selected: dict[str, Path] = {}

    def add(p: Path) -> None:
        if not p.is_file():
            raise ValueError(f"Missing selected source: {p.relative_to(root)}")
        if p.is_symlink() or not p.resolve().is_relative_to(root):
            raise ValueError(f"Source must be a regular in-tree file: {p}")
        relative = p.relative_to(root).as_posix()
        if not excluded(relative):
            selected[relative] = p

    def walk(folder: Path, suffixes: set[str] | None = None) -> None:
        if not folder.is_dir():
            raise ValueError(f"Missing selected directory: {folder.relative_to(root)}")
        for current, dirs, names in os.walk(folder):
            dirs[:] = sorted(d for d in dirs if d.lower() not in EXCLUDED_DIRS
                             and not (Path(current) / d).is_symlink())
            for name in sorted(names):
                p = Path(current) / name
                if suffixes is None or p.suffix.lower() in suffixes:
                    add(p)

    for name in ROOT_FILES:
        add(root / name)
    for folder in ("Soul-engine", "KugouMusic.NET", "scripts", "patches", "config", "licenses", "docs"):
        walk(root / folder)
    for name in VERIFICATION_DOCS:
        add(root / "verification" / name)
    for name in PROBES:
        walk(root / "verification" / name, {".cs", ".csproj"})
    return sorted(selected.items())


def public_bytes(relative: str, source: Path) -> tuple[bytes, str | None]:
    """Only documentation is sanitized; runtime source and notices stay byte-identical."""
    raw = source.read_bytes()
    if relative == "KugouMusic.NET/README.md":
        text = raw.decode("utf-8")
        clean = re.sub(r"[?&]sealed_token=[^\"\s&<>]+", "", text)
        if clean != text:
            return clean.encode("utf-8"), "Removed an upstream third-party chart query credential; attribution retained."
    if relative in {"verification/LARGE-BUFFER-AUDIT.md", "verification/LARGE-BUFFER-USAGE.md"}:
        text = raw.decode("utf-8")
        clean = re.sub(r"`[A-Za-z]:[\\/][^`\r\n]+`", "`<旧版便携目录>`", text)
        if clean != text:
            return clean.encode("utf-8"), "Replaced a local deployment directory in historical documentation."
    return raw, None


def privacy_issues(relative: str, data: bytes) -> list[str]:
    if Path(relative).suffix.lower() not in TEXT_SUFFIXES and Path(relative).name not in {".gitignore", ".gitattributes"}:
        return []
    try:
        text = data.decode("utf-8-sig")
    except UnicodeDecodeError:
        return []
    # This exact artificial ID is an upstream unit-test fixture, not a device
    # observed on the user's machine. Leave the source intact and only exempt
    # the documented dummy from the endpoint privacy rule.
    text = text.replace("{0.0.0.00000000}.{a1b2c3d4-1234-5678-90ab-cdef12345678}", "<synthetic-test-endpoint>")
    rules = (
        ("local user/Desktop path", r"[A-Za-z]:[\\/](?:Users[\\/][^\\/\s]+[\\/]|Desktop[\\/])"),
        ("private render endpoint", r"\{0\.0\.0\.00000000\}\.\{[0-9a-fA-F-]{36}\}"),
        ("upstream chart query credential", r"[?&]sealed_token=[^\"\s&<>]{6,}"),
        ("private key block", r"-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----"),
        ("GitHub credential shape", r"\bgh[pousr]_[A-Za-z0-9]{30,}\b"),
        ("GitHub fine-grained credential shape", r"\bgithub_pat_[A-Za-z0-9_]{35,}\b"),
    )
    return [f"{relative}: {name}" for name, pattern in rules if re.search(pattern, text)]


def structural_checks(root: Path) -> dict:
    project_references = 0
    for project in root.rglob("*.csproj"):
        document = ET.parse(project)
        for item in document.iter("ProjectReference"):
            include = item.attrib.get("Include", "")
            if not include or "$" in include or "*" in include:
                continue
            referenced = project.parent / include.replace("\\", "/")
            if not referenced.is_file():
                raise ValueError(f"Missing project reference: {project.relative_to(root)} -> {include}")
            project_references += 1
    cargo_paths = 0
    for manifest in root.rglob("Cargo.toml"):
        document = tomllib.loads(manifest.read_text(encoding="utf-8-sig"))
        workspace = document.get("workspace", {})
        for member in workspace.get("members", []):
            if "*" not in member and not (manifest.parent / member / "Cargo.toml").is_file():
                raise ValueError(f"Missing workspace member: {member}")
            cargo_paths += 1
        tables = [document.get(key, {}) for key in ("dependencies", "dev-dependencies", "build-dependencies")]
        tables.append(workspace.get("dependencies", {}))
        for target in document.get("target", {}).values():
            tables.extend(target.get(key, {}) for key in ("dependencies", "dev-dependencies", "build-dependencies"))
        for dependencies in tables:
            for dep in dependencies.values():
                if isinstance(dep, dict) and "path" in dep:
                    if not (manifest.parent / dep["path"] / "Cargo.toml").is_file():
                        raise ValueError(f"Missing Cargo dependency path in {manifest.relative_to(root)}: {dep['path']}")
                    cargo_paths += 1
    docs = [root / name for name in ROOT_FILES if name.endswith(".md")]
    docs += sorted((root / "docs").glob("*.md"))
    docs += [root / "verification/README.md", root / "licenses/README.md"]
    local_links = 0
    for doc in docs:
        text = doc.read_text(encoding="utf-8-sig")
        for link in re.findall(r"!?\[[^\]]*\]\(([^)]+)\)", text):
            if link.startswith(("#", "http:", "https:", "mailto:")):
                continue
            path = link.split("#", 1)[0]
            if path and not (doc.parent / path).exists():
                raise ValueError(f"Missing document target: {doc.relative_to(root)} -> {path}")
            local_links += 1
    expected_defaults = {
        "UseSoulPlayback": True, "SoulExclusive": True, "SoulSampleRate": 0,
        "SoulResampler": "soxr", "SoulResamplingQuality": "maximum", "SoulPhase": "minimum",
        "SoulDeviceBufferMs": 200, "SoulReadAheadMs": 3000, "MusicQuality": "high",
        "SoulAutoSwitchDevices": True, "AppTheme": "SilverMint", "AutoCheckUpdate": False,
    }
    defaults = json.loads((root / "config/portable-defaults.json").read_text(encoding="utf-8-sig"))
    if defaults != expected_defaults:
        raise ValueError("Portable defaults differ from the approved safe configuration")
    for a, b in (("Soul-engine/LICENSE", "licenses/Soul-AGPL-3.0.txt"),
                 ("KugouMusic.NET/LICENSE", "licenses/Kugou-MIT.txt"),
                 ("Soul-engine/r8brain-free-src-master/LICENSE", "licenses/r8brain-LICENSE.txt")):
        if (root / a).read_bytes() != (root / b).read_bytes():
            raise ValueError(f"Original license copy differs: {b}")
    provenance = json.loads((root / "config/upstream-source.json").read_text(encoding="utf-8"))
    ui = provenance["uiUpstream"]
    if ui["author"] != "Linsxyx" or ui["readmeVersionLabel"] != "v4.1.0" or ui["exactTag"] is not None or ui["exactCommit"] is not None:
        raise ValueError("UI attribution differs from the source-verified v4.1.0-labelled master snapshot")
    if not provenance["integration"].get("finalVersionOnly"):
        raise ValueError("Public source must describe only the final integration")
    for document in ("README.md", "README-ZH.md", "CREDITS.md"):
        content = (root / document).read_text(encoding="utf-8")
        if "Linsxyx" not in content or "v4.1.0" not in content:
            raise ValueError(f"UI author/version attribution missing from {document}")
    original_soxr = root / "licenses/soxr/soxr-0.1.3-source.tar.gz"
    if sha256(original_soxr.read_bytes()) != "db6ca1b1e8405c6ef92f8294fc123d910abf0a114003b3f0f13fa57a95fd62d0":
        raise ValueError("libsoxr corresponding source archive changed")
    return {"projectReferences": project_references, "cargoPaths": cargo_paths,
            "localDocumentationLinks": local_links, "portableDefaults": "approved",
            "originalLicenseCopies": "identical", "soxrOriginalArchive": "verified",
            "uiUpstreamVersion": "v4.1.0-labelled master snapshot (exact tag/commit unknown)",
            "finalVersionOnly": True}


def existing_files(root: Path) -> dict[str, dict]:
    result = {}
    for current, dirs, names in os.walk(root):
        # The verification command may also be used after the user's git init.
        dirs[:] = sorted(d for d in dirs if d != ".git")
        for name in sorted(names):
            p = Path(current) / name
            relative = p.relative_to(root).as_posix()
            if relative == "SOURCE-MANIFEST.json":
                continue
            if p.is_symlink():
                raise ValueError(f"Unexpected symlink in prepared source: {relative}")
            result[relative] = {"bytes": p.stat().st_size, "sha256": sha256(p.read_bytes())}
    return result


def verify(root: Path) -> dict:
    root = root.resolve()
    manifest = json.loads((root / "SOURCE-MANIFEST.json").read_text(encoding="utf-8"))
    actual = existing_files(root)
    if manifest["files"] != actual:
        expected = manifest["files"]
        missing = sorted(set(expected) - set(actual))
        extra = sorted(set(actual) - set(expected))
        changed = sorted(k for k in set(actual) & set(expected) if actual[k] != expected[k])
        raise ValueError(f"Snapshot differs: missing={missing}, extra={extra}, changed={changed}")
    issues = []
    for relative in actual:
        if excluded(relative):
            issues.append(f"Excluded/generated payload present: {relative}")
        issues.extend(privacy_issues(relative, (root / relative).read_bytes()))
    if issues:
        raise ValueError("\n".join(issues))
    return {"passed": True, "files": len(actual), "snapshotHashes": "verified",
            "privacyRules": "passed (not a substitute for manual review)",
            **structural_checks(root)}


def compare_previous_release(root: Path, files: list[tuple[str, Path]]) -> dict:
    archive = root / "release/Soul-Kugou-FmStrategies-Defaults-Source.zip"
    if not archive.is_file():
        return {"available": False, "note": "No historical release archive was provided for comparison."}
    selected = dict(files)
    count = 0
    with zipfile.ZipFile(archive) as z:
        for name in z.namelist():
            if not name.startswith(("Soul-engine/", "KugouMusic.NET/")) or excluded(name):
                continue
            if Path(name).suffix.lower() not in RUNTIME_SUFFIXES:
                continue
            if name not in selected or z.read(name) != selected[name].read_bytes():
                raise ValueError(f"Runtime source/resource differs from the completed release: {name}")
            count += 1
    return {"available": True, "name": archive.name, "sha256": sha256(archive.read_bytes()),
            "runtimeFilesCompared": count, "runtimeIdentical": True}


def export(root: Path, destination: Path, archive: Path) -> dict:
    root = root.resolve()
    destination = destination.resolve()
    archive = archive.resolve()
    if destination == root.parent or destination.is_relative_to(root) or root.is_relative_to(destination):
        raise ValueError("Destination must be a fresh separate directory, not the source or its parent/child")
    if destination.exists() or archive.exists():
        raise ValueError("Refusing to overwrite existing destination/archive; choose a new --destination/--stamp")
    if not archive.is_relative_to(root / "release"):
        raise ValueError("Source archive must stay in the source workspace's release directory")
    selected = source_files(root)
    previous = compare_previous_release(root, selected)
    # Check everything before creating the new destination; never delete on error.
    for relative, source in selected:
        data, _ = public_bytes(relative, source)
        issues = privacy_issues(relative, data)
        if issues:
            raise ValueError("\n".join(issues))
    destination.mkdir(parents=True, exist_ok=False)
    transformations = []
    for relative, source in selected:
        target = destination / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        data, note = public_bytes(relative, source)
        if note:
            target.write_bytes(data)
            transformations.append({"path": relative, "action": note})
        else:
            shutil.copy2(source, target)
    checks = structural_checks(destination)
    files = existing_files(destination)
    manifest = {
        "format": 1, "project": "Soul-Kugou", "baseline": "FmStrategies-Defaults",
        "preparedAt": datetime.now().astimezone().isoformat(timespec="seconds"),
        "licenseIndex": "LICENSE.md", "runtimeChangedByPreparation": False,
        "previousRelease": previous, "documentationTransformations": transformations,
        "checks": checks, "files": files,
    }
    (destination / "SOURCE-MANIFEST.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    verification = verify(destination)
    archive.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as z:
        for relative in [*files, "SOURCE-MANIFEST.json"]:
            z.write(destination / relative, destination.name + "/" + relative)
    with zipfile.ZipFile(archive) as z:
        if z.testzip() is not None:
            raise ValueError("Source archive CRC verification failed")
        expected = {*files, "SOURCE-MANIFEST.json"}
        archived = {name.removeprefix(destination.name + "/") for name in z.namelist()}
        if archived != expected:
            raise ValueError("Source archive entries differ from prepared directory")
        for relative in expected:
            if z.read(destination.name + "/" + relative) != (destination / relative).read_bytes():
                raise ValueError(f"Source archive data differs: {relative}")
    return {**verification, "destination": str(destination), "archive": str(archive),
            "archiveBytes": archive.stat().st_size, "archiveSHA256": sha256(archive.read_bytes()),
            "zipCRCAndPayloads": "verified", "runtimeSource": previous,
            "documentationTransformations": transformations}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--destination", type=Path)
    parser.add_argument("--stamp", default=datetime.now().strftime("%Y%m%d"))
    parser.add_argument("--verify", type=Path, help="Verify an existing prepared snapshot; no writes")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    try:
        if args.verify is not None:
            result = verify(args.verify)
        else:
            if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]*", args.stamp):
                raise ValueError("Invalid archive stamp")
            default_name = "Soul-Kugou-GitHub" if root.name == "Soul-Kugou-Integration" else root.name + "-Export"
            destination = args.destination or root.parent / default_name
            archive = root / "release" / f"Soul-Kugou-GitHub-Source-{args.stamp}.zip"
            result = export(root, destination, archive)
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0
    except (ValueError, OSError, KeyError, ET.ParseError, zipfile.BadZipFile, tomllib.TOMLDecodeError) as error:
        print(f"SOURCE PREPARATION FAILED: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
