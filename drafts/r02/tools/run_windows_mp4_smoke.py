#!/usr/bin/env python3
"""Native MP4 clip smoke on the host. No FFmpeg, network, or generated media at runtime.
The pinned source fixtures were authored from synthetic test patterns. A Linux
run verifies the harness, not Windows compatibility or playback qualification.
"""
import argparse
import base64
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from fractions import Fraction
from pathlib import Path

from check_mp4_clip import structure

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures" / "windows-mp4-smoke"
NAMES = {
    "avc-aac-no-b", "avc-aac-bframes", "hevc-aac-bframes",
    "avc-negative-ctts-bframes", "avc-delayed-audio-bframes",
}
SHA256 = re.compile(r"[a-f0-9]{64}\Z")
COMMIT = re.compile(r"[a-f0-9]{40}(?:[a-f0-9]{24})?\Z")
MAX_FIXTURE = 16 * 1024 * 1024


def need(ok, message):
    if not ok:
        raise RuntimeError(message)


def sha(path):
    if not path.exists():
        return None
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def source_entries(manifest):
    need(manifest.get("schema_version") == 1, "fixture schema")
    need(isinstance(manifest.get("fixture_generator_sha256"), str)
         and SHA256.fullmatch(manifest["fixture_generator_sha256"]), "generator hash")
    rows = manifest.get("fixtures")
    need(isinstance(rows, list) and len(rows) == len(NAMES), "fixture count")
    need({row["name"] for row in rows} == NAMES, "exact fixture names")
    for row in rows:
        name = row["name"]
        need(row["file"] == name + ".mp4.b64", "fixture path")
        need(isinstance(row["sha256"], str) and SHA256.fullmatch(row["sha256"]), "fixture hash")
        need(type(row["size_bytes"]) is int and 0 < row["size_bytes"] <= MAX_FIXTURE, "fixture extent")
        need(row["start_ms"] == 3200 and row["duration_ms"] == 20000, "fixture window")
        need(isinstance(row.get("expected", {}).get("output_sha256"), str)
             and SHA256.fullmatch(row["expected"]["output_sha256"]), "qualified output pin")
    return rows


def decode_fixture(row, destination):
    file = FIXTURES / row["file"]
    need(file.is_file() and file.stat().st_size <= 2 * MAX_FIXTURE, "fixture text extent")
    # Canonical alphabet only; tolerate CRLF/newline wrapping of the checked-in base64.
    data = base64.b64decode(b"".join(file.read_bytes().split()), validate=True)
    need(len(data) == row["size_bytes"], "decoded fixture size")
    need(hashlib.sha256(data).hexdigest() == row["sha256"], "decoded fixture SHA")
    destination.write_bytes(data)
    need(sha(destination) == row["sha256"], "source write SHA")


def invoke(exe, src, dst, start=3200, duration=20000, consent=True):
    cmd = [str(exe), "clip", "-i", str(src), "--start-ms", str(start),
           "--duration-ms", str(duration)]
    if consent:
        cmd.append("--allow-metadata-loss")
    cmd.append(str(dst))
    return subprocess.run(cmd, capture_output=True, timeout=120, shell=False)


def positive(exe, src, dst, row):
    start, duration = row["start_ms"], row["duration_ms"]
    before = sha(src)
    need(before == row["sha256"] and not dst.exists(), "positive precondition")
    p = invoke(exe, src, dst, start, duration)
    need(p.returncode == 0, f'{row["name"]} failed: {p.stderr.decode("utf-8", "replace")}')
    need(dst.is_file() and 0 < dst.stat().st_size <= MAX_FIXTURE, "output extent")
    need(sha(src) == before, "source modified")
    need(sha(dst) == row["expected"]["output_sha256"], "output differs from qualified exact fixture")
    report = json.loads(p.stdout.decode("utf-8"))
    need(report.get("profile") == "mp4-stream-copy-clip", "CLI profile")
    need(report.get("requested_start_ms") == start and report.get("requested_duration_ms") == duration,
         "CLI requested window")
    scale = report.get("movie_timescale")
    need(type(scale) is int and scale > 0, "CLI timescale")
    for field in ("actual_start_ticks", "actual_duration_ticks"):
        need(type(report.get(field)) is int, "CLI tick type")
    need(Fraction(report["actual_start_ticks"], scale) == Fraction(start, 1000), "CLI exact start")
    need(Fraction(report["actual_duration_ticks"], scale) == Fraction(duration, 1000), "CLI exact duration")
    need(report.get("actual_range_kind") == "visible_movie_timeline"
         and report.get("metadata_loss_allowed") is True
         and report.get("start_policy") == "preceding_sync_sample_preroll_or_aligned_visible_start", "CLI policy")
    # Independently inspect the MP4 edit-list and movie duration, not just CLI claims.
    movie = structure(dst)
    need(Fraction(movie["movie_duration"], movie["movie_scale"]) == Fraction(duration, 1000),
         "output movie duration")
    need(len(movie["tracks"]) == 2, "output video+audio track count")
    need(all(t["edits"] and sum(e[0] for e in t["edits"]) == movie["movie_duration"]
             for t in movie["tracks"]), "output track edit extent")
    return {
        "name": row["name"], "input_sha256": before, "output_sha256": sha(dst),
        "cli_result": report, "output_size_bytes": dst.stat().st_size,
        "movie": movie, "source_unchanged": True, "exit": p.returncode,
    }


def negative(exe, name, src, dst, start=3200, duration=20000, consent=True):
    src_before, dst_before = sha(src), sha(dst)
    need(src_before is not None, "negative source missing")
    p = invoke(exe, src, dst, start, duration, consent)
    src_after, dst_after = sha(src), sha(dst)
    need(p.returncode != 0, f"{name}: unexpected success")
    need(src_before == src_after and dst_before == dst_after, f"{name}: input/output modified")
    need(not p.stdout.strip(), f"{name}: success-like stdout")
    return {
        "name": name, "exit": p.returncode,
        "source_unchanged": True, "output_unchanged": True,
        "source_sha256_before": src_before, "source_sha256_after": src_after,
        "output_sha256_before": dst_before, "output_sha256_after": dst_after,
        "stderr": p.stderr.decode("utf-8", "replace")[-2000:],
    }


def windows_filesystem(directory):
    """Query the actual Windows volume of the hardlink test, not the runner label."""
    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    volume = ctypes.create_unicode_buffer(32768)
    query_path = kernel.GetVolumePathNameW
    query_path.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD]
    query_path.restype = wintypes.BOOL
    need(query_path(str(directory), volume, len(volume)), "Windows volume path query failed")
    fs = ctypes.create_unicode_buffer(256)
    query_info = kernel.GetVolumeInformationW
    query_info.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, wintypes.DWORD,
                           ctypes.POINTER(wintypes.DWORD), ctypes.POINTER(wintypes.DWORD),
                           ctypes.POINTER(wintypes.DWORD), wintypes.LPWSTR, wintypes.DWORD]
    query_info.restype = wintypes.BOOL
    need(query_info(volume.value, None, 0, None, None, None, fs, len(fs)),
         "Windows filesystem query failed")
    need(fs.value.upper() == "NTFS", "Windows hardlink fixture must run on NTFS")
    return fs.value


def main():
    need(__debug__, "assertions required for structural MP4 check")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--artifact-dir", required=True, type=Path)
    parser.add_argument("--source-sha", required=True)
    args = parser.parse_args()
    need(COMMIT.fullmatch(args.source_sha), "source commit SHA")
    need(args.candidate.is_absolute() and args.artifact_dir.is_absolute(), "absolute paths required")
    candidate, artifacts = args.candidate.resolve(), args.artifact_dir.resolve()
    need(candidate.is_file(), "candidate binary missing")
    host = platform.system()
    need(host in {"Windows", "Linux"}, "unsupported harness host")
    if os.environ.get("GITHUB_SHA"):
        need(args.source_sha == os.environ["GITHUB_SHA"], "CI source SHA mismatch")
    if host == "Windows":
        need(candidate.suffix.lower() == ".exe", "Windows executable path expected")
        with candidate.open("rb") as f:
            need(f.read(2) == b"MZ", "candidate not a PE executable")
    artifacts.mkdir(parents=True, exist_ok=True)
    report_path = artifacts / "smoke.json"
    executable = artifacts / "rffmpeg.exe"
    outputs = artifacts / "outputs"
    need(not report_path.exists() and not executable.exists() and not outputs.exists(), "artifact collision")
    outputs.mkdir()
    manifest_path = FIXTURES / "manifest.json"
    manifest_hash = sha(manifest_path)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    rows = source_entries(manifest)
    exe_hash = sha(candidate)
    shutil.copyfile(candidate, executable)
    if host != "Windows":
        executable.chmod(executable.stat().st_mode | stat.S_IXUSR)
    need(sha(executable) == exe_hash, "candidate artifact SHA mismatch")
    positives, negatives = [], []
    # The actual tested executable and all source/output paths include spaces
    # and Cyrillic. Artifacts retain portable ASCII names.
    with tempfile.TemporaryDirectory(prefix="ferrum smoke ") as tmp:
        work = Path(tmp) / "Проверка MP4 с пробелами"
        work.mkdir()
        filesystem = windows_filesystem(work) if host == "Windows" else None
        tested_exe = work / "rffmpeg тест.exe"
        shutil.copy2(executable, tested_exe)
        need(sha(tested_exe) == exe_hash, "tested executable SHA mismatch")
        srcs, dsts = {}, {}
        for row in rows:
            name = row["name"]
            src, dst = work / f"{name} источник.mp4", work / f"{name} результат.mp4"
            decode_fixture(row, src)
            srcs[name], dsts[name] = src, dst
            record = positive(tested_exe, src, dst, row)
            positives.append(record)
            target = outputs / (name + ".mp4")
            shutil.copyfile(dst, target)
            need(sha(target) == record["output_sha256"], "artifact output SHA")
            negatives.append(negative(tested_exe, "no-clobber-" + name, src, dst))
        src = srcs["avc-aac-bframes"]
        def reject(label, source=src, dest=None, **options):
            dst = dest if dest is not None else work / (label + " результат.mp4")
            negatives.append(negative(tested_exe, label, source, dst, **options))
        reject("metadata-ack-required", consent=False)
        reject("same-file", dest=src)
        hardlink = work / "жесткая ссылка.mp4"
        os.link(src, hardlink)  # Mandatory on Windows; no fallback or skipped link.
        need(os.path.samefile(src, hardlink), "hardlink identity not proven")
        need(src.stat().st_nlink >= 2 and hardlink.stat().st_nlink >= 2, "hardlink count")
        reject("hardlink", dest=hardlink)
        need(os.path.samefile(src, hardlink), "hardlink replaced")
        corrupt = work / "испорченный.mp4"
        corrupt.write_bytes(b"not an ISO BMFF file\x00")
        reject("corrupt", source=corrupt)
        truncated = work / "обрезанный.mp4"
        truncated.write_bytes(src.read_bytes()[:64])
        reject("truncated", source=truncated)
        reject("start-past-end", start=30000)
        reject("duration-past-end", duration=30000)
        reject("zero-duration", duration=0)
        reject("overlap-leading-empty-edit", source=srcs["avc-delayed-audio-bframes"], start=0)
        need(all(sha(srcs[row["name"]]) == row["sha256"] for row in rows),
             "source fixture changed after negatives")
        need(sha(tested_exe) == exe_hash and sha(candidate) == exe_hash, "candidate changed")
        need(not list(work.rglob(".fm-r02-*.tmp")), "temporary output leak")
    need(sha(manifest_path) == manifest_hash, "manifest changed")
    result = {
        "schema_version": 1, "source_sha": args.source_sha, "candidate_sha256": exe_hash,
        "manifest_sha256": manifest_hash, "fixture_generator_sha256": manifest["fixture_generator_sha256"],
        "platform": host, "qualification": "WINDOWS_NATIVE_SMOKE_PASS" if host == "Windows" else "LINUX_HARNESS_ONLY",
        "runner_image": {k: os.environ.get(k) for k in ("ImageOS", "ImageVersion", "RUNNER_OS", "RUNNER_ARCH")},
        "python_version": platform.python_version(), "machine": platform.machine(),
        "hardlink_filesystem": filesystem, "hardlink_identity_tested": True,
        "positives": positives, "negatives": negatives,
    }
    report_path.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"{result['qualification']}: {len(positives)} positives; {len(negatives)} negatives")


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"MP4 smoke FAILED: {exc}", file=sys.stderr)
        raise
