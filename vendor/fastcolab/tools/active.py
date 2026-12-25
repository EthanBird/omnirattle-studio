"""Use official OAuth and a temporary store for a single unbound runtime."""
import argparse
import hashlib
import os
import subprocess
import tempfile
from pathlib import Path

from colab_cli.common import state
from colab_cli.state import SessionState, StateStore


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("fastcolab")
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    assignments = state.client.list_assignments()
    if len(assignments) != 1:
        raise SystemExit("Expected exactly one live runtime. Use fastcolab sessions to inspect them.")
    a = assignments[0]
    info = a.runtime_proxy_info
    # Preserve a known kernel when there is already a matching local binding.
    session = next((s for s in state.store.list().values() if s.endpoint == a.endpoint), None)
    if session is None:
        name = "active-" + hashlib.sha256(a.endpoint.encode()).hexdigest()[:10]
        session = SessionState(name=name, endpoint=a.endpoint, url=info.url, token=info.token,
                               accelerator=a.accelerator.value, variant=a.variant.name,
                               machine_shape=a.machine_shape.name)
    session.url = info.url
    session.token = info.token
    session.token_expires_at = info.expires_at()
    with tempfile.TemporaryDirectory(prefix="fastcolab-") as scratch:
        store = Path(scratch) / "sessions.json"
        StateStore(str(store)).add(session)
        base = [args.fastcolab, "--config", str(store)]
        if args.check:
            # No real log, no fallback, no filenames printed. The only
            # remote calls here are list_assignments and directory listing.
            env = dict(os.environ, USERPROFILE=scratch, HOME=scratch,
                       FASTCOLAB_UPSTREAM=str(Path(scratch)/"no-fallback"))
            result = subprocess.run([*base, "ls", "-s", session.name],
                                    env=env, stdout=subprocess.DEVNULL, timeout=45)
            if result.returncode == 0:
                print("Live runtime directory listing succeeded.")
            return result.returncode
        print(f"Temporary session {session.name}. Exit closes the shell and leaves the VM running.",
              flush=True)
        return subprocess.call([*base, "shell", "-s", session.name])


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except KeyboardInterrupt:
        raise SystemExit(130)
    except Exception as exc:
        raise SystemExit(f"Runtime lookup failed ({type(exc).__name__}). Check colab sessions.") from None
