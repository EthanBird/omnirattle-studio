"""End-to-end wall-clock benchmark, with both commands using the same local server."""
import argparse
import json
import math
import shutil
import statistics
import subprocess as sp
import time
from pathlib import Path

from loopback import FAST, fixture

parser = argparse.ArgumentParser()
parser.add_argument("--official", type=int, default=5)
parser.add_argument("--fast", type=int, default=25)
parser.add_argument("--output", type=Path, default=Path("bench.json"))
parser.add_argument("--binary", type=Path, default=FAST)
options = parser.parse_args()
original = shutil.which("colab")
fast = options.binary.resolve()
cases = ["version", "--help", "url -s demo", "log -s demo -n 1", "ls -s demo", "exec -s demo -f demo.py"]
prompt = b"fastcolab> "
now = time.perf_counter_ns


def read_prompt(p):
    out = bytearray()
    while not out.endswith(prompt):
        chunk = p.stdout.read1(65536)
        if not chunk:
            raise RuntimeError("shell closed")
        out.extend(chunk)
    return bytes(out[:-len(prompt)])


def sample(exe, cmd):
    start = now()
    p = sp.run([exe, *cmd.split()], stdout=sp.PIPE, **common)
    elapsed = (now() - start)/1e6
    assert p.returncode == 0, (cmd, p.returncode, p.stdout)
    return elapsed, p.stdout


def shell_sample(p, cmd):
    start = now()
    p.stdin.write(cmd.encode() + b"\n")
    p.stdin.flush()
    data = read_prompt(p)
    return (now() - start)/1e6, data


def stats(values):
    return dict(median_ms=round(statistics.median(values), 4),
                p95_ms=round(sorted(values)[math.ceil(0.95*len(values))-1], 4),
                samples_ms=[round(t, 4) for t in values])


def check(cmd, reference, output):
    if cmd == "--help":
        for text in [b"exec", b"upload", b"sessions", b"version"]:
            assert text in reference and text in output
    else:
        assert reference.replace(b"\r\n", b"\n") == output.replace(b"\r\n", b"\n"), (cmd, reference, output)


with fixture() as fx:
    common = dict(env=fx["env"], cwd=fx["home"], stderr=sp.DEVNULL)
    baseline = {}
    results = {"official": "google-colab-cli 0.8.1", "results": {}}
    start = now()
    with sp.Popen([fast,"shell","--prompt"], stdin=sp.PIPE, stdout=sp.PIPE, **common) as shell:
        assert read_prompt(shell) == b""
        results["first_prompt_ms"] = round((now()-start)/1e6, 4)
        for cmd in cases:
            # One warmup per implementation. Measure consecutive shell calls
            # separately, without another process writing to the same mock kernel.
            _, baseline[cmd] = sample(original, cmd)
            check(cmd, baseline[cmd], sample(fast,cmd)[1])
            check(cmd, baseline[cmd], shell_sample(shell,cmd)[1])
            times = {"original": [], "rust": [], "shell": []}
            for _ in range(options.official):
                duration, output = sample(original, cmd)
                check(cmd, baseline[cmd], output)
                times["original"].append(duration)
            for _ in range(options.fast):
                duration, output = sample(fast,cmd)
                check(cmd, baseline[cmd], output)
                times["rust"].append(duration)
            for _ in range(options.fast):
                duration, output = shell_sample(shell,cmd)
                check(cmd, baseline[cmd], output)
                times["shell"].append(duration)
            row = {key:stats(value) for key,value in times.items()}
            for key in ("rust","shell"):
                row[key]["speedup"] = round(statistics.median(times["original"])/statistics.median(times[key]),1)
            results["results"][cmd] = row
            print(cmd, *(f"{k}={v['median_ms']}ms {v.get('speedup','')}x" for k,v in row.items()),flush=True)
            options.output.write_text(json.dumps(results,indent=2)+"\n", encoding="utf-8")
        # Alternate script names so the last_execution field always changes.
        # This isolates the cost of the durable atomic state write in a shell.
        (fx["home"]/"second.py").write_text("print(42)\n")
        varied=[]
        reference=baseline["exec -s demo -f demo.py"]
        for i in range(options.fast):
            script="second.py" if i%2==0 else "demo.py"
            duration, output=shell_sample(shell, f"exec -s demo -f {script}")
            check("exec", reference, output)
            varied.append(duration)
        results["alternating_scripts_shell"]=stats(varied)
        print("alternating scripts, shell ms", statistics.median(varied),flush=True)
        options.output.write_text(json.dumps(results,indent=2)+"\n", encoding="utf-8")
        shell.stdin.write(b"exit\n")
        shell.stdin.flush()
        assert shell.wait(timeout=5)==0
