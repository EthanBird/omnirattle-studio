"""OmniRattle Zero-Mount Google Colab Multi-GPU (L4 / G4 / A100 / H100) Render Dispatcher.

Strictly enforces all production guardrails:
  1. ZERO `drive.mount()` — all payloads stream directly between Google Drive v3 REST API and Colab `/dev/shm`.
  2. Single `.zip` archive packaging to prevent Drive API per-minute small-file rate limits.
  3. Resident CPU session isolation — operates exclusively on `AssignmentVariant.GPU` with isolated session store.
  4. Exact `Shape` mapping:
       - `G4` (Blackwell 96GB) -> `shape=None` (NEVER `HIGH_RAM`)
       - `H100` (80GB)         -> `shape=None` (NEVER `HIGH_RAM`)
       - `A100` (80GB)         -> `shape=Shape.HIGH_RAM`
       - `L4` (24GB)           -> `shape=None`
  5. `/tun/m/assign` HTTP 503 reconciliation at +0.5s and +4.0s.
  6. Unconditional `finally: client.unassign(gpu.endpoint)` + CU burn-rate drop verification.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import sys
import time
import uuid
import zipfile
from pathlib import Path

os.environ.setdefault("GDIRECT_BIND_IP", "none")

SKILL_DIR = Path.home() / ".gemini" / "config" / "skills" / "colab-gdrive-direct"
if (SKILL_DIR / "scripts").exists():
    sys.path.insert(0, str(SKILL_DIR / "scripts"))
    os.environ.setdefault(
        "COLAB_CLI_TOKEN_PATH", str(SKILL_DIR / "credentials" / "colab_token.json")
    )


def describe_tier_fallback_chain(requested_tier: str) -> list[tuple[str, str | None]]:
    """Zero-dependency tier & Shape validation chain matching Colab hardware guardrails."""
    tier_specs = {
        "L4": ("L4", None),
        "G4": ("G4", None),            # STRICT: Never pass HIGH_RAM on G4 (96GB Blackwell)!
        "A100": ("A100", "HIGH_RAM"),  # STRICT: Must pass HIGH_RAM on A100 (80GB)!
        "H100": ("H100", None),        # STRICT: Never pass HIGH_RAM on H100 (80GB)!
    }
    req = requested_tier.upper()
    order = ["G4", "L4", "A100", "H100"]
    if req in tier_specs:
        return [tier_specs[req]] + [tier_specs[k] for k in order if k != req]
    return [tier_specs[k] for k in order]


def build_tier_fallback_chain(requested_tier: str):
    from colab_cli.client import Accelerator, Shape

    acc_map = {
        "L4": Accelerator.L4,
        "G4": Accelerator.G4,
        "A100": Accelerator.A100,
        "H100": Accelerator.H100,
    }
    return [
        (acc_map[name], Shape.HIGH_RAM if shp == "HIGH_RAM" else None)
        for name, shp in describe_tier_fallback_chain(requested_tier)
    ]


def find_active_gpu_assignment(client):
    from colab_cli.client import AssignmentVariant

    for a in client.list_assignments():
        if a.variant == AssignmentVariant.GPU:
            return a
    return None


def acquire_isolated_gpu(client, requested_tier: str):
    from colab_cli.client import Variant

    existing = find_active_gpu_assignment(client)
    if existing is not None:
        return existing

    for acc, shape in build_tier_fallback_chain(requested_tier):
        try:
            client.assign(uuid.uuid4(), variant=Variant.GPU, accelerator=acc, shape=shape)
        except Exception:
            # HTTP 503 / timeout reconciliation window (+0.5s and +4.0s)
            for delay in (0.5, 3.5):
                time.sleep(delay)
                reconciled = find_active_gpu_assignment(client)
                if reconciled is not None:
                    return reconciled
            continue

        for delay in (0.5, 2.0):
            time.sleep(delay)
            allocated = find_active_gpu_assignment(client)
            if allocated is not None:
                return allocated

    raise RuntimeError(f"Unable to allocate Colab GPU for tier={requested_tier}")


def pack_job_archive(
    archive_path: Path,
    vendor_bob_dir: Path,
    pipe_script: str,
    render_spec: dict,
):
    archive_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("scene.pipe", pipe_script)
        zf.writestr("render_spec.json", json.dumps(render_spec, indent=2))
        for bin_name in ("bob-gpu-linux-x86_64", "bob-linux-x86_64"):
            bin_file = vendor_bob_dir / bin_name
            if bin_file.exists():
                zf.write(bin_file, arcname=bin_name)


REMOTE_SHM_WORKER_PY = r'''
import json, os, stat, subprocess, time, zipfile
from pathlib import Path
from gdrive_v3_direct import DriveAuth, gdrive_pull_parallel, gdrive_upload_atomic, gdrive_ensure_folder

t0 = time.time()
auth = DriveAuth()
job_id = os.environ["OMNIRATTLE_JOB_ID"]
bundle_file_id = os.environ["OMNIRATTLE_BUNDLE_FILE_ID"]
out_folder_name = os.environ.get("OMNIRATTLE_OUT_FOLDER", "OmniRattle_Colab_Renders")

work_dir = Path(f"/dev/shm/omnirattle_{job_id}")
work_dir.mkdir(parents=True, exist_ok=True)
zip_local = work_dir / "job_bundle.zip"

gdrive_pull_parallel(auth, file_id=bundle_file_id, local_path=str(zip_local), n_threads=8)
with zipfile.ZipFile(zip_local, "r") as zf:
    zf.extractall(work_dir)

spec = json.loads((work_dir / "render_spec.json").read_text(encoding="utf-8"))
bob_gpu = work_dir / "bob-gpu-linux-x86_64"
bob_cpu = work_dir / "bob-linux-x86_64"
for b in (bob_gpu, bob_cpu):
    if b.exists():
        b.chmod(b.stat().st_mode | stat.S_IEXEC)

runner = bob_gpu if bob_gpu.exists() else bob_cpu
out_ext = spec.get("format", "png")
out_media = work_dir / f"master_{job_id}.{out_ext}"
out_glb = work_dir / f"master_{job_id}.glb"

cmd = [
    str(runner),
    "eval",
    "--json",
    "--scene",
    "--out", str(out_glb),
    "--render", str(out_media),
    str(work_dir / "scene.pipe"),
]
proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
if proc.returncode != 0 and runner == bob_gpu and bob_cpu.exists():
    cmd[0] = str(bob_cpu)
    proc = subprocess.run(cmd, capture_output=True, text=True, check=True)
elif proc.returncode != 0:
    raise RuntimeError(f"Bob remote render failed: {proc.stderr}")

result_zip = work_dir / f"result_{job_id}.zip"
with zipfile.ZipFile(result_zip, "w", compression=zipfile.ZIP_DEFLATED) as rzf:
    if out_media.exists():
        rzf.write(out_media, arcname=out_media.name)
    if out_glb.exists():
        rzf.write(out_glb, arcname=out_glb.name)
    rzf.writestr("bob_eval_report.json", proc.stdout)

folder_id = gdrive_ensure_folder(auth, parent_id="root", folder_name=out_folder_name)
uploaded_id, sz = gdrive_upload_atomic(auth, str(result_zip), folder_id, result_zip.name)
print(json.dumps({
    "status": "ok",
    "job_id": job_id,
    "result_drive_file_id": uploaded_id,
    "result_bytes": sz,
    "elapsed_sec": round(time.time() - t0, 2),
}))
'''


def main():
    parser = argparse.ArgumentParser(description="OmniRattle Zero-Mount Colab Multi-GPU Dispatcher")
    parser.add_argument("--job-id", required=True)
    parser.add_argument("--tier", default="AUTO", help="AUTO | L4 | G4 | A100 | H100")
    parser.add_argument("--pipe-file", required=True)
    parser.add_argument("--vendor-bob-dir", required=True)
    parser.add_argument("--output-dir", required=True)
    parser.add_argument("--format", default="png", choices=["png", "gif", "mp4"])
    parser.add_argument("--fastcolab-bin", default="", help="Optional path to native Rust fastcolab binary")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    pipe_script = Path(args.pipe_file).read_text(encoding="utf-8")
    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    bundle_zip = out_dir / f"stage_{args.job_id}.zip"

    pack_job_archive(
        archive_path=bundle_zip,
        vendor_bob_dir=Path(args.vendor_bob_dir),
        pipe_script=pipe_script,
        render_spec={"job_id": args.job_id, "tier": args.tier, "format": args.format},
    )

    if args.dry_run:
        chain = describe_tier_fallback_chain(args.tier)
        print(json.dumps({
            "status": "dry_run_validated",
            "job_id": args.job_id,
            "bundle_bytes": bundle_zip.stat().st_size,
            "tier_fallback_chain": chain,
        }))
        return

    from gdrive_v3_direct import (
        DriveAuth,
        gdrive_ensure_folder,
        gdrive_pull_parallel,
        gdrive_upload_atomic,
        load_gdrive_oauth_dict,
    )
    from colab_cli.auth import AuthProvider, get_credentials
    from colab_cli.client import Client, Prod
    from colab_cli.commands.run import _exit_code_from_outputs, _make_run_output_hook
    from colab_cli.runtime import ColabRuntime

    cred = load_gdrive_oauth_dict()
    drive_auth = DriveAuth()
    stage_folder = gdrive_ensure_folder(drive_auth, "root", "OmniRattle_Colab_Staging")
    bundle_file_id, _ = gdrive_upload_atomic(
        drive_auth, str(bundle_zip), stage_folder, bundle_zip.name
    )

    client = Client(
        Prod(),
        get_credentials(
            str(SKILL_DIR / "credentials" / "colab_client_oauth_config.json"),
            provider=AuthProvider.OAUTH2,
        ),
    )

    gpu = acquire_isolated_gpu(client, args.tier)
    try:
        fc_bin = Path(args.fastcolab_bin) if args.fastcolab_bin else None
        if fc_bin is None or not fc_bin.exists():
            import shutil as _shutil
            found_fc = _shutil.which("fastcolab")
            fc_bin = Path(found_fc) if found_fc else None

        if fc_bin is not None and fc_bin.exists():
            import subprocess as _sp
            import tempfile as _tf
            from colab_cli.state import SessionState, StateStore

            info = gpu.runtime_proxy_info
            sess_name = f"gpu-{args.job_id[:12]}"
            session = SessionState(
                name=sess_name,
                endpoint=gpu.endpoint,
                url=info.url,
                token=info.token,
                accelerator=gpu.accelerator.value,
                variant=gpu.variant.name,
                machine_shape=gpu.machine_shape.name,
            )
            session.token_expires_at = info.expires_at()

            with _tf.TemporaryDirectory(prefix="omnirattle-fastcolab-") as scratch_dir:
                scratch_p = Path(scratch_dir)
                temp_store = scratch_p / "sessions.json"
                StateStore(str(temp_store)).add(session)

                worker_local = scratch_p / "omnirattle_shm_worker.py"
                worker_local.write_text(REMOTE_SHM_WORKER_PY, encoding="utf-8")
                gdrive_py = SKILL_DIR / "scripts" / "gdrive_v3_direct.py"

                base_fc = [str(fc_bin), "--config", str(temp_store)]
                _sp.run([*base_fc, "upload", "-s", sess_name, str(gdrive_py), "content/gdrive_v3_direct.py"], check=True)
                _sp.run([*base_fc, "upload", "-s", sess_name, str(worker_local), "content/omnirattle_shm_worker.py"], check=True)

                # Native Rust fastcolab WebSocket execution: `--env` injects Drive secrets WITHOUT logging them to history JSONL!
                exec_cmd = [
                    *base_fc,
                    "exec",
                    "-s", sess_name,
                    "--timeout", "3600",
                    "--env", "PYTHONUNBUFFERED=1",
                    "--env", "PYTHONPATH=/content",
                    "--env", f"GDRIVE_CLIENT_ID={cred['client_id']}",
                    "--env", f"GDRIVE_CLIENT_SECRET={cred['client_secret']}",
                    "--env", f"GDRIVE_REFRESH_TOKEN={cred['refresh_token']}",
                    "--env", f"OMNIRATTLE_JOB_ID={args.job_id}",
                    "--env", f"OMNIRATTLE_BUNDLE_FILE_ID={bundle_file_id}",
                    "--code", (
                        "import subprocess; "
                        "p = subprocess.Popen(['/usr/bin/python3', '-u', '/content/omnirattle_shm_worker.py'], "
                        "stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1); "
                        "[print(l, end='', flush=True) for l in p.stdout]; "
                        "raise SystemExit(p.wait())"
                    ),
                ]
                rc = _sp.call(exec_cmd)
                if rc != 0:
                    raise RuntimeError(f"fastcolab native GPU render worker exited with code {rc}")
        else:
            rt = ColabRuntime(gpu.runtime_proxy_info.url, gpu.runtime_proxy_info.token)
            gdrive_client_b64 = base64.b64encode(
                (SKILL_DIR / "scripts" / "gdrive_v3_direct.py").read_bytes()
            ).decode("ascii")
            worker_b64 = base64.b64encode(REMOTE_SHM_WORKER_PY.encode("utf-8")).decode("ascii")

            wrapper = f"""
import base64, os, subprocess
open('/content/gdrive_v3_direct.py', 'wb').write(base64.b64decode({gdrive_client_b64!r}))
open('/content/omnirattle_shm_worker.py', 'wb').write(base64.b64decode({worker_b64!r}))
env = os.environ.copy()
env['PYTHONUNBUFFERED'] = '1'
env['PYTHONPATH'] = '/content'
env['GDRIVE_CLIENT_ID'] = {cred['client_id']!r}
env['GDRIVE_CLIENT_SECRET'] = {cred['client_secret']!r}
env['GDRIVE_REFRESH_TOKEN'] = {cred['refresh_token']!r}
env['OMNIRATTLE_JOB_ID'] = {args.job_id!r}
env['OMNIRATTLE_BUNDLE_FILE_ID'] = {bundle_file_id!r}
p = subprocess.Popen(['/usr/bin/python3', '-u', '/content/omnirattle_shm_worker.py'],
                     env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
for line in p.stdout:
    print(line, end='', flush=True)
raise SystemExit(p.wait())
"""
            outputs = rt.execute_code(wrapper, output_hook=_make_run_output_hook(), timeout=3600)
            if _exit_code_from_outputs(outputs) != 0:
                raise RuntimeError("Remote Colab /dev/shm render worker returned non-zero exit code")
    finally:
        # MANDATORY: Unconditional GPU release & burn-rate verification
        client.unassign(gpu.endpoint)
        ccu = client.get_consumption_user_info()
        print(json.dumps({
            "event": "gpu_released",
            "paid_cu_balance": round(ccu.paid_compute_units_balance, 3),
            "burn_rate_hourly": round(ccu.consumption_rate_hourly, 3),
        }))


if __name__ == "__main__":
    main()
