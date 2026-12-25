"""Run protocol checks with the google-colab-cli environment's bundled Tornado."""
import json
import shutil
import subprocess
import time
from filelock import ReadWriteLock
from loopback import FAST, TOKEN, fixture

with fixture() as f:
    def run(*args, exe=FAST, rc=0, stdin=b""):
        p = subprocess.run([exe, *args], input=stdin, cwd=f["home"], env=f["env"],
                           capture_output=True, timeout=30)
        assert TOKEN.encode() not in p.stdout + p.stderr
        assert p.returncode == rc, (args, p.returncode, p.stdout, p.stderr)
        return p.stdout.replace(b"\r\n", b"\n"), p.stderr

    for args in [("version",),("url","-s","demo"),("log","-s","demo","-n","1"),
                 ("ls","-s","demo"),("exec","-s","demo","-f","demo.py")]:
        actual = run(*args)[0]
        expected = run(*args, exe=shutil.which("colab"))[0]
        assert actual == expected, (args, actual,expected)
        print("matched", *args,flush=True)
    src = f["home"] / "data.bin"
    src.write_bytes(bytes(range(256)))
    remote = "content/示例 + #?.bin"
    run("upload", "-s", "demo", src, remote)
    run("download", "-s", "demo", remote, "output.bin")
    assert (f["home"] / "output.bin").read_bytes() == src.read_bytes()
    run("rm", "-s", "demo", remote)
    assert not f["files"]
    assert b"401" in run("ls","-s","demo","denied",rc=1)[1]
    assert run("exec", "-s", "demo", stdin=b"print(42)\n")[0] == b"42\n"
    assert run("exec","-s","demo","--code","sys.exit(7)",rc=7)[0] == b""
    assert b"timeout" in run("exec","-s","demo","--code","hang","--timeout","0.05",rc=1)[1]
    assert b"disconnected" in run("exec","-s","demo","--code","lost",rc=1)[1]
    for cmd in ["hang","lost"]:
        assert f["requests"].count(cmd)==1
    store=json.loads(f["store"].read_text())
    assert store["demo"]["running"] is None
    store["demo"].update(kernel_id=None,session_id=None,minor_version_extension=1)
    f["store"].write_text(json.dumps(store))
    run("exec","-s","demo","--code","plot","--output-image","img.png")
    assert (f["home"]/"img.png").read_bytes()==b"\x01\x02\x03"
    state=json.loads(f["store"].read_text())["demo"]
    assert state["minor_version_extension"]==1 and state["kernel_id"] and state["session_id"]
    assert state["running"] is None and state["last_execution"][0]=="stdin"
    run("log","-s","demo","-t","execution","-n","1","-o","export.jsonl")
    assert json.loads((f["home"]/"export.jsonl").read_text())["code"]=="plot"
    assert run("shell","-s","demo",stdin=b"ls\npy print(42)\nexit\n")[0]==b"test/\na.txt\nz.txt\n42\n"
    assert run("ls")[0].endswith(b"test/\na.txt\nz.txt\n")
    assert run("exec","--code","print(42)","-s","demo","--env","X=synthetic-env-value")[0]==b"42\n"
    assert "synthetic-env-value" in f["requests"][-1] and "synthetic-env-value" not in f["history"].read_text()
    # Ensure lock compatibility with the exact Python library used by upstream.
    lock = ReadWriteLock(str(f["store"])+".lock", is_singleton=False)
    with lock.write_lock():
        reader = subprocess.Popen([FAST,"url","-s","demo"], env=f["env"], stdout=subprocess.PIPE)
        time.sleep(0.2)
        assert reader.poll() is None
    assert b"runtime:a" in reader.communicate(timeout=5)[0] and reader.returncode == 0
    # A long execution must publish BUSY, then clear it on timeout while
    # preserving an unrelated concurrent update, even on Windows.
    with subprocess.Popen([FAST,"exec","-s","demo","--code","hang","--timeout","1.5"],
                          env=f["env"], stdout=subprocess.PIPE,stderr=subprocess.PIPE) as slow:
        for _ in range(50):
            time.sleep(0.02)
            with lock.read_lock():
                if json.loads(f["store"].read_text())["demo"]["running"]:
                    break
        else:
            raise AssertionError("busy status not visible")
        assert b"BUSY (exec(stdin))" in run("status","--local","-s","demo")[0]
        with lock.write_lock():
            changed=json.loads(f["store"].read_text())
            changed["demo"]["other_update"]=789
            f["store"].write_text(json.dumps(changed))
        assert b"timeout" in slow.communicate(timeout=5)[1]
    state=json.loads(f["store"].read_text())["demo"]
    assert state["other_update"]==789 and state["running"] is None
    lock.close()
    large = json.dumps({"event_type":"execution","code":"abc","outputs":["x"*45000]})
    last = json.dumps({"event_type":"automation","op":"last"})
    f["history"].write_bytes((large+"\r\n  \r\n"+last+"\r\n").encode())
    assert run("log","-s","demo","-n","1")[0]==b"[] AUTO: last\n"
    assert run("log","-s","demo","-n","2")[0]==b"[] EXEC: abc...\n[] AUTO: last\n"
    assert run("log","-s","../unsafe",rc=1)[1]
    state["token_expires_at"]="2001-01-01T00:00:00Z"
    f["store"].write_text(json.dumps({"demo":state}))
    assert b"official colab" in run("ls","-s","demo",rc=1)[1]
    assert TOKEN not in f["history"].read_text()
    print("passed file transfers, errors, stdin, exit codes, timeouts, kernel creation, history, shell, and fallback checks")
