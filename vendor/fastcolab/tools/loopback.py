"""Local-only Jupyter HTTP and WebSocket fixture. Never evaluates input code."""
import asyncio
import base64
import json
import os
import sys
import tempfile
import threading
import uuid
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from pathlib import Path

import tornado.httpserver
import tornado.netutil
import tornado.web
import tornado.websocket

ROOT = Path(__file__).resolve().parents[1]
FAST = ROOT / "target/release" / ("fastcolab.exe" if os.name == "nt" else "fastcolab")
TOKEN = "synthetic+proxy=/1234"
KID = "test-kernel"


class Contents(tornado.web.RequestHandler):
    def prepare(self):
        if self.get_query_argument("colab-runtime-proxy-token", "") != TOKEN or self.get_query_argument("authuser") != "0":
            raise tornado.web.HTTPError(403)

    def get(self, path):
        if path == "denied":
            raise tornado.web.HTTPError(401)
        if path == "content":
            self.write({"type": "directory", "content": [
                {"name": "z.txt", "type": "file"}, {"name": "test", "type": "directory"},
                {"name": "a.txt", "type": "file"}]})
        elif path in self.settings["files"]:
            self.write(self.settings["files"][path])
        else:
            raise tornado.web.HTTPError(404)

    def put(self, path):
        data = json.loads(self.request.body)
        assert data["path"] == path and data["chunk"] == 1
        base64.b64decode(data["content"], validate=True)
        self.settings["files"][path] = data
        self.set_status(201)
        self.write({"name": path})

    def delete(self, path):
        del self.settings["files"][path]
        self.set_status(204)


class Kernels(tornado.web.RequestHandler):
    def prepare(self):
        if self.request.headers.get("X-Colab-Runtime-Proxy-Token") != TOKEN:
            raise tornado.web.HTTPError(403)

    def get(self):
        self.write({"id": KID, "name": "python3", "execution_state": "idle",
                    "last_activity": "2026-01-01T00:00:00.000000Z", "connections": 1})

    def post(self):
        assert json.loads(self.request.body)["name"] == "python3"
        self.set_status(201)
        self.get()


class Channels(tornado.websocket.WebSocketHandler):
    def open(self):
        assert self.get_query_argument("session_id")
        assert self.get_query_argument("token") == TOKEN
        assert self.request.headers["X-Colab-Runtime-Proxy-Token"] == TOKEN
        self.set_nodelay(True)

    def on_message(self, message):
        req = json.loads(message)
        header = req["header"]
        assert header["msg_type"] == "execute_request" and not req["content"]["allow_stdin"]
        code = req["content"]["code"]
        self.settings["requests"].append(code)

        def emit(kind, content, channel="iopub", parent=header):
            ident = str(uuid.uuid4())
            self.write_message({"header": {"msg_type": kind, "msg_id": ident, "session": "kernel", "version": "5.3"},
                                "channel": channel, "parent_header": parent, "msg_type": kind,
                                "msg_id": ident, "metadata": {}, "content": content, "buffers": []})

        emit("status", {"execution_state": "busy"})
        if code.strip() == "hang":
            return
        if code.strip() == "lost":
            self.close()
            return
        reply = {"status": "ok", "execution_count": 1}
        if "os.makedirs('/content'" not in code:
            emit("stream", {"name": "stdout", "text": "must not leak\n"}, parent={"msg_id": "unrelated"})
            if "sys.exit" in code:
                reply.update(status="error", ename="SystemExit", evalue="7", traceback=["exit"])
                emit("error", reply)
            elif "print(42)" in code:
                emit("stream", {"name": "stdout", "text": "42\n"})
            elif code.strip() == "plot":
                emit("display_data", {"data": {"image/png": "AQID"}, "metadata": {}})
            else:
                emit("stream", {"name": "stderr", "text": "unexpected source\n"})
        # The shell reply is allowed to arrive before IOPub becomes idle.
        emit("execute_reply", reply, "shell")
        emit("status", {"execution_state": "idle"})


@contextmanager
def fixture():
    ready = threading.Event()
    ctx = {"requests": [], "files": {}}

    def server():
        async def serve():
            app = tornado.web.Application([
                (r"/api/contents/(.*)", Contents),
                (r"/api/kernels(?:/test-kernel)?", Kernels),
                (r"/api/kernels/test-kernel/channels", Channels),
            ], requests=ctx["requests"], files=ctx["files"], log_function=lambda req: None)
            sock = tornado.netutil.bind_sockets(0, address="127.0.0.1")[0]
            http = tornado.httpserver.HTTPServer(app)
            http.add_socket(sock)
            loop = asyncio.get_running_loop()
            event = asyncio.Event()
            ctx.update(port=sock.getsockname()[1], stop=lambda: loop.call_soon_threadsafe(event.set))
            ready.set()
            await event.wait()
            http.stop()
            await http.close_all_connections()
        asyncio.run(serve())

    thread = threading.Thread(target=server, daemon=True)
    thread.start()
    assert ready.wait(10)
    try:
        with tempfile.TemporaryDirectory(prefix="fastcolab-test-") as folder:
            home = Path(folder)
            config = home / ".config/colab-cli"
            history = config / "history"
            history.mkdir(parents=True)
            env = dict(os.environ, USERPROFILE=folder, HOME=folder, PYTHONUTF8="1",
                       NO_PROXY="*", PYTHON_KEYRING_BACKEND="keyring.backends.null.Keyring",
                       FASTCOLAB_UPSTREAM=str(home / "no-python-fallback"))
            for name in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
                env.pop(name, None)
            (config / "settings.json").write_text('{"enable_update_check":false}')
            state = {"demo": {"name": "demo", "url": "http://127.0.0.1:%d" % ctx["port"],
                              "endpoint": "runtime:a", "token": TOKEN, "accelerator": "T4", "variant": "GPU",
                              "token_expires_at": (datetime.now(timezone.utc) + timedelta(hours=1)).isoformat(),
                              "kernel_id": KID, "session_id": "demo-session"}}
            store = config / "sessions.json"
            store.write_text(json.dumps(state))
            (history / "demo.jsonl").write_text('{"event_type":"execution","code":"print(42)","timestamp":"2026-01-02T00:00:00.123Z"}\n')
            (home / "demo.py").write_text("print(42)\n")
            ctx.update(home=home, store=store, env=env, history=history / "demo.jsonl")
            yield ctx
    finally:
        ctx["stop"]()
        thread.join(5)
