"""Isolated end-to-end tests against a real local `codex app-server` binary.

No real sessions, ~/.codex, SSH configs, or external services are touched.
"""

from __future__ import annotations

import asyncio
import base64
import contextlib
import json
import os
import shutil
import ssl
import subprocess
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import httpx
import websockets

BRIDGE = os.environ.get("RIGHTY_TEST_BRIDGE")


class _Owner:
    """Second client on the fixture socket. Only the owner sends RPCs here."""

    def __init__(self, ws):
        self.ws = ws
        self.seq = 0

    async def call(self, method, params):
        self.seq += 1
        await self.ws.send(json.dumps({"id": self.seq, "method": method, "params": params}))
        async with asyncio.timeout(15):
            while True:
                msg = json.loads(await self.ws.recv())
                if "method" in msg or msg.get("id") != self.seq:
                    continue
                if "error" in msg:
                    raise RuntimeError(msg["error"])
                return msg["result"]


def _text(s: str) -> list[dict[str, Any]]:
    return [{"type": "text", "text": s, "text_elements": []}]


def _stop_proc(p: subprocess.Popen[Any]) -> None:
    if p.poll() is None:
        p.terminate()
        try:
            p.wait(3)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
    for stream in (p.stdin, p.stdout, p.stderr):
        if stream is not None:
            try:
                stream.close()
            except OSError:
                pass


class _FixtureState:
    def __init__(self, private: bool) -> None:
        self.private = private
        self.incoming = threading.Event()
        self.go = threading.Event()
        self.calls: list[dict[str, Any]] = []


def _make_handler(state: _FixtureState):
    class Backend(BaseHTTPRequestHandler):
        def log_message(self, *args: Any) -> None:
            pass

        def do_POST(self) -> None:
            try:
                self._respond()
            except (BrokenPipeError, ConnectionResetError):
                if state.private or not state.go.is_set():
                    raise

        def _respond(self) -> None:
            length = int(self.headers["Content-Length"])
            payload = json.loads(self.rfile.read(length))
            state.calls.append(payload)
            n = len(state.calls)

            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()

            def emit(kind: str, **kw: Any) -> None:
                msg = f"event: {kind}\ndata: {json.dumps(dict(type=kind, **kw))}\n\n"
                self.wfile.write(msg.encode("utf-8"))
                self.wfile.flush()

            emit("response.created", response={"id": f"resp_{n}", "status": "in_progress"})
            if n == 1:
                state.incoming.set()
                state.go.wait(20)
            if n == (1 if state.private else 2):
                item: dict[str, Any] = {
                    "type": "function_call",
                    "name": "exec_command",
                    "id": "fc_1",
                    "call_id": "call_1",
                    "arguments": json.dumps({"cmd": "touch righty-test-only; sleep 1; echo started; sleep 2; echo done", "yield_time_ms": 5000}),
                }
                emit("response.output_item.added", output_index=0, item=item)
            else:
                item = {
                    "type": "message",
                    "id": f"msg_{n}",
                    "role": "assistant",
                    "content": [],
                }
                emit("response.output_item.added", output_index=0, item=item)
                emit(
                    "response.output_text.delta",
                    item_id=item["id"],
                    output_index=0,
                    content_index=0,
                    delta="righty-ok",
                )
                item["content"] = [{"type": "output_text", "text": "righty-ok"}]
            emit("response.output_item.done", output_index=0, item=item)
            emit(
                "response.completed",
                response={"id": f"resp_{n}", "status": "completed", "output": [item]},
            )

    return Backend


def _setup_fixture_home(root: Path, api_port: int) -> tuple[Path, Path]:
    home = root / "codex"
    home.mkdir()
    project = root / "project"
    project.mkdir()
    for bot_id, display in (("tasker", "Tasker"), ("reviewer", "Reviewer")):
        plugin = home / f"plugins/cache/righty/{bot_id}/1.0.0"
        (plugin / ".codex-plugin").mkdir(parents=True)
        (plugin / ".codex-plugin/plugin.json").write_text(
            json.dumps(
                {
                    "name": bot_id,
                    "description": f"{display} fixture",
                    "version": "1.0.0",
                    "skills": "./skills/",
                    "interface": {
                        "displayName": display,
                        "shortDescription": f"{display} lab fixture",
                    },
                }
            ),
            encoding="utf-8",
        )
        skill = plugin / f"skills/delegate-{bot_id}"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text(
            f"---\nname: delegate-{bot_id}\ndescription: Righty test fixture\n---\n\n"
            "Fixture for testing plugin recognition only.\n",
            encoding="utf-8",
        )
    (home / "config.toml").write_text(
        f"""
model_provider = "lab"
model = "gpt-5.4"
[model_providers.lab]
name = "Righty localhost fixture"
base_url = "http://127.0.0.1:{api_port}/v1"
wire_api = "responses"
supports_websockets = false
[plugins."tasker@righty"]
enabled = true
[plugins."reviewer@righty"]
enabled = true
[analytics]
enabled = false
[features]
shell_snapshot = false
plugins = true
""",
        encoding="utf-8",
    )
    return home, project


class _StdioJsonRpc:
    """Minimal async-friendly wrapper over a stdio Codex app-server process."""

    def __init__(self, proc: subprocess.Popen[Any]) -> None:
        self.proc = proc
        self._seq = 0
        self._lock = threading.Lock()
        self._pending: dict[int, Any] = {}
        self.events: list[dict[str, Any]] = []
        self._cond = threading.Condition()
        self._reader = threading.Thread(target=self._read_loop, daemon=True)
        self._reader.start()
        self.call(
            "initialize",
            {
                "clientInfo": {"name": "stdio_fixture_owner", "version": "0.1"},
                "capabilities": {"experimentalApi": True, "requestAttestation": False},
            },
        )
        self.send({"method": "initialized"})

    def _read_loop(self) -> None:
        assert self.proc.stdout is not None
        for line in self.proc.stdout:
            msg = json.loads(line)
            with self._cond:
                if "id" in msg and "method" not in msg:
                    self._pending[msg["id"]] = msg
                else:
                    self.events.append(msg)
                self._cond.notify_all()

    def send(self, payload: dict[str, Any]) -> None:
        assert self.proc.stdin is not None
        with self._lock:
            self.proc.stdin.write((json.dumps(payload) + "\n").encode("utf-8"))
            self.proc.stdin.flush()

    def call(self, method: str, params: dict[str, Any], timeout: float = 12.0) -> Any:
        with self._cond:
            self._seq += 1
            req_id = self._seq
        self.send({"id": req_id, "method": method, "params": params})
        end = time.monotonic() + timeout
        with self._cond:
            while req_id not in self._pending:
                remaining = end - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError(f"stdio call timeout: {method}")
                self._cond.wait(remaining)
            msg = self._pending.pop(req_id)
        if "error" in msg:
            raise RuntimeError(msg["error"])
        return msg["result"]

    def wait_event(self, pred, timeout: float = 15.0) -> dict[str, Any]:
        end = time.monotonic() + timeout
        idx = 0
        with self._cond:
            while True:
                while idx < len(self.events):
                    ev = self.events[idx]
                    idx += 1
                    if pred(ev):
                        return ev
                remaining = end - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError("stdio event timeout")
                self._cond.wait(remaining)


def _wait_socket(path: Path, proc: subprocess.Popen[Any], timeout: float = 8.0) -> None:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if path.is_socket():
            return
        if proc.poll() is not None:
            raise RuntimeError(f"codex exited early: {proc.returncode}")
        time.sleep(0.05)
    raise TimeoutError(f"Socket not created: {path}")


@contextlib.asynccontextmanager
async def _serve_bridge(root, home, project, sock, tid):
    base = root / ".local/state/righty-mobile"
    state_dir = base / "managed"
    state_dir.mkdir(parents=True, mode=0o700)

    def authorize_project(enabled):
        rules = {"thread_ids": [tid], "cwds": [str(project)] if enabled else []}
        tmp = base / "allowlist.tmp"
        tmp.write_text(json.dumps(rules))
        tmp.replace(base / "allowlist.json")

    authorize_project(False)
    # Close the actual upstream transport to test approval replay across reconnects.
    relay = home / "app-server-control/app-server-control.sock"
    relay.parent.mkdir(exist_ok=True)
    writers = set()

    async def pump(reader, writer):
        try:
            while data := await reader.read(65536):
                writer.write(data)
                await writer.drain()
        except (ConnectionError, OSError):
            pass
        finally:
            writer.close()

    async def forward(reader, writer):
        upstream, sink = await asyncio.open_unix_connection(sock)
        writers.add(writer)
        try:
            await asyncio.gather(pump(reader, sink), pump(upstream, writer))
        finally:
            writers.discard(writer)

    async def reconnect():
        for writer in list(writers):
            writer.close()

    async with await asyncio.start_unix_server(forward, relay):
        proc = await asyncio.create_subprocess_exec(
            str(Path(BRIDGE).resolve()), cwd=project, stdin=-1, stdout=-1,
            env={"HOME": str(root), "CODEX_HOME": str(home), "PATH": os.environ["PATH"],
                 "RIGHTY_NO_AUTOSTART": "1"},
        )
        try:
            proc.stdin.write(b"network localhost\npair\n")
            async with asyncio.timeout(10):
                while True:
                    msg = json.loads(await proc.stdout.readline())
                    if msg["ready"] and msg["connected"] and msg["code"]:
                        break
            port = int(msg["url"].rsplit(":", 1)[1].rstrip("/"))
            yield msg["code"], authorize_project, state_dir / "tls/cert.pem", port, reconnect, proc
        finally:
            proc.stdin.close()
            try:
                await asyncio.wait_for(proc.wait(), 4)
            except TimeoutError:
                proc.kill()
                await proc.wait()
            await reconnect()


@unittest.skipUnless(BRIDGE, "set RIGHTY_TEST_BRIDGE to the managed executable")
class TestCodexE2E(unittest.IsolatedAsyncioTestCase):
    async def test_shared_live_server_flow(self) -> None:
        await self._shared_live_server_flow(queued=False)

    async def test_shared_queue_to_steer(self) -> None:
        await self._shared_live_server_flow(queued=True)

    async def _shared_live_server_flow(self, queued: bool) -> None:
        codex_exe = shutil.which("codex")
        if not codex_exe:
            self.skipTest("codex CLI not found in PATH")

        state = _FixtureState(private=False)
        with tempfile.TemporaryDirectory(dir="/tmp") as td, contextlib.ExitStack() as stack:
            root = Path(td).resolve()
            api = ThreadingHTTPServer(("127.0.0.1", 0), _make_handler(state))
            threading.Thread(target=api.serve_forever, daemon=True).start()
            stack.callback(api.server_close)
            stack.callback(api.shutdown)
            stack.callback(state.go.set)

            home, project = _setup_fixture_home(root, api.server_port)
            sock = root / "shared.sock"
            env = {
                "PATH": os.environ["PATH"],
                "CODEX_HOME": str(home),
                "HOME": str(root),
                "RUST_LOG": "off",
                "USER": "righty-e2e",
            }
            proc = await asyncio.to_thread(
                subprocess.Popen,
                [codex_exe, "app-server", "--listen", f"unix://{sock}"],
                cwd=project,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
            )
            stack.callback(_stop_proc, proc)
            _wait_socket(sock, proc)

            # Owner client creates thread and starts a turn.
            async with websockets.unix_connect(str(sock), uri="ws://localhost/") as ws:
                owner_rpc = _Owner(ws)
                await owner_rpc.call("initialize", {
                    "clientInfo": {"name": "e2e_owner", "version": "1"},
                    "capabilities": {"experimentalApi": True, "requestAttestation": False},
                })
                await ws.send(json.dumps({"method": "initialized"}))
                started = await owner_rpc.call(
                    "thread/start",
                    {
                        "cwd": str(project),
                        "approvalPolicy": "untrusted",
                        "sandbox": "read-only",
                        "modelProvider": "lab",
                    },
                )
                tid = started["thread"]["id"]
                run_id = (
                    await owner_rpc.call(
                        "turn/start",
                        {"threadId": tid, "input": _text("e2e-start")},
                    )
                )["turn"]["id"]
                self.assertTrue(state.incoming.wait(10.0))

                # Start Righty Mobile HTTPS bridge
                async with _serve_bridge(root, home, project, sock, tid) as fixture:
                    code, authorize_project, cert, port, reconnect, helper = fixture
                    ssl_ctx = ssl.create_default_context(cafile=str(cert))
                    async with httpx.AsyncClient(
                        base_url=f"https://127.0.0.1:{port}",
                        verify=ssl_ctx, trust_env=False,
                        timeout=15.0,
                    ) as client:
                        pr = await client.post(
                            "/api/pair/exchange",
                            json={"code": code, "deviceName": "E2E"},
                        )
                        self.assertEqual(pr.status_code, 200)
                        csrf = pr.json()["csrfToken"]
                        dev_id = pr.json()["device"]["id"]
                        hdrs = {"X-CSRF-Token": csrf}

                        # Subscribe SSE and verify live snapshot + streaming + approval
                        events: list[tuple[str, dict[str, Any]]] = []
                        stop_sse = asyncio.Event()

                        async def read_sse() -> None:
                            cur_ev = ""
                            async with client.stream("GET", f"/api/threads/{tid}/events") as resp:
                                async for line in resp.aiter_lines():
                                    if stop_sse.is_set():
                                        break
                                    if line.startswith("event:"):
                                        cur_ev = line.split(":", 1)[1].strip()
                                    elif line.startswith("data:") and cur_ev:
                                        events.append((cur_ev, json.loads(line[5:].strip())))
                                        cur_ev = ""

                        sse_task = asyncio.create_task(read_sse())
                        try:
                            for _ in range(100):
                                if any(e == "snapshot" for e, _ in events):
                                    break
                                await asyncio.sleep(0.03)
                            snap = next(d for e, d in events if e == "snapshot")
                            self.assertEqual(snap["mode"], "live")
                            self.assertEqual(snap["activeTurnId"], run_id)

                            # Apply a supported thread setting while a mock response is running.
                            catalog = (await client.get(f"/api/threads/{tid}/models")).json()["models"]
                            if catalog:
                                model = catalog[0]
                                settings = {"model": model["id"], "effort": (model["efforts"] or [None])[0],
                                            "serviceTier": None}
                                updated = await client.post(f"/api/threads/{tid}/model", headers=hdrs, json=settings)
                                self.assertEqual(updated.json(), settings)

                            # Stale steer rejected
                            r_stale = await client.post(
                                f"/api/threads/{tid}/steer",
                                headers=hdrs,
                                json={"text": "wrong", "expectedTurnId": "stale-turn"},
                            )
                            self.assertEqual(r_stale.status_code, 409)

                            # Bot mentions require a new turn for both current and legacy clients.
                            for steer_body in (
                                {"text": "blocked", "botIds": ["tasker", "reviewer"], "expectedTurnId": run_id},
                                {"text": "请 [@Tasker](plugin://tasker@righty) 处理", "botId":"tasker", "expectedTurnId": run_id},
                            ):
                                r_bot_steer = await client.post(
                                    f"/api/threads/{tid}/steer",
                                    headers=hdrs,
                                    json=steer_body,
                                )
                                self.assertEqual(r_bot_steer.status_code, 400, r_bot_steer.text)
                                self.assertEqual(r_bot_steer.json()["error"], "bot_requires_new_turn_or_queue")

                            if not queued:
                                # Valid steer accepted
                                r_steer = await client.post(
                                    f"/api/threads/{tid}/steer",
                                    headers=hdrs,
                                    json={"text": "righty-mobile-steer", "expectedTurnId": run_id},
                                )
                                self.assertEqual(r_steer.status_code, 200)

                            else:
                                # A pending message must be editable, then move into this turn exactly once.
                                queue_url = f"/api/threads/{tid}/queue"
                                waiting = await client.post(queue_url, headers=hdrs, json={"text": "original-waiting"})
                                self.assertEqual(waiting.status_code, 200)
                                entry = waiting.json()["queuedSubmission"]
                                action_url = queue_url + "/" + entry["id"]
                                edit = await client.post(action_url + "/edit", headers=hdrs,
                                                         json={"text": "edited-for-steer", "revision": entry["revision"]})
                                self.assertEqual(edit.status_code, 200)
                                edited = edit.json()["queue"][0]
                                self.assertEqual(edited["id"], entry["id"])
                                self.assertEqual(edited["text"], "edited-for-steer")
                                old = await client.post(action_url + "/steer", headers=hdrs,
                                                        json={"revision": entry["revision"], "expectedTurnId": run_id})
                                self.assertEqual(old.status_code, 409)
                                steer = await client.post(action_url + "/steer", headers=hdrs,
                                                          json={"revision": edited["revision"], "expectedTurnId": run_id})
                                self.assertEqual(steer.status_code, 200)
                                self.assertEqual(steer.json()["queue"], [])
                                again = await client.post(action_url + "/steer", headers=hdrs,
                                                          json={"revision": edited["revision"], "expectedTurnId": run_id})
                                self.assertEqual(again.status_code, 409)

                            # Let mock backend emit approval request
                            state.go.set()
                            for _ in range(200):
                                if any(e == "approval_requested" for e, _ in events):
                                    break
                                await asyncio.sleep(0.05)
                            self.assertTrue(any(e == "approval_requested" for e, _ in events))

                            # Force bridge reconnect and wait for approval replay on new epoch!
                            old_epoch = next(d["connectionEpoch"] for e, d in events if e == "approval_requested")
                            await reconnect()
                            replayed = None
                            for _ in range(200):
                                for ev_name, ev_data in reversed(events):
                                    if (
                                        ev_name == "approval_requested"
                                        and ev_data.get("connectionEpoch", 0) > old_epoch
                                    ):
                                        replayed = ev_data
                                        break
                                if replayed is not None:
                                    break
                                await asyncio.sleep(0.05)
                            self.assertIsNotNone(
                                replayed, "Approval was not replayed after reconnect"
                            )

                            # Choose the real server-provided reject option (decline or cancel)
                            opt_ids = [o["id"] for o in replayed["options"]]
                            self.assertTrue(
                                any(o["style"] == "danger" for o in replayed["options"]),
                                f"Expected a danger reject option in {replayed['options']}",
                            )
                            if "decline" in opt_ids:
                                reject_opt = "decline"
                            elif "cancel" in opt_ids:
                                reject_opt = "cancel"
                            else:
                                reject_opt = next(
                                    o["id"] for o in replayed["options"] if o["style"] == "danger"
                                )

                            stale = await client.post(
                                f"/api/threads/{tid}/approvals/{replayed['requestId']}/respond",
                                headers=hdrs, json={"optionId": reject_opt, "connectionEpoch": old_epoch},
                            )
                            self.assertEqual(stale.status_code, 409, stale.text)
                            r_app = await client.post(
                                f"/api/threads/{tid}/approvals/{replayed['requestId']}/respond",
                                headers=hdrs,
                                json={
                                    "optionId": "accept" if queued else reject_opt,
                                    "connectionEpoch": replayed["connectionEpoch"],
                                },
                            )
                            self.assertEqual(r_app.status_code, 200, r_app.text)

                            repeated = await client.post(
                                f"/api/threads/{tid}/approvals/{replayed['requestId']}/respond",
                                headers=hdrs, json={"optionId": reject_opt, "connectionEpoch": replayed["connectionEpoch"]},
                            )
                            self.assertEqual(repeated.status_code, 409, repeated.text)
                            # Wait for turn completion/interruption + approval_resolved
                            for _ in range(200):
                                if any(
                                    e == "turn_completed" and d.get("turn", {}).get("id") == run_id
                                    for e, d in events
                                ):
                                    break
                                await asyncio.sleep(0.05)
                            self.assertNotIn("original-waiting", json.dumps(state.calls))
                            self.assertTrue(any(e == "approval_resolved" for e, _ in events))
                            self.assertFalse((project / "righty-test-only").exists())
                            if queued:
                                commands = [(e, d.get("item", d).get("outputPreview")) for e, d in events
                                            if e == "command_output" or d.get("item", {}).get("type") == "commandExecution"]
                                self.assertTrue(any(e == "command_output" and "started" in text
                                                    for e, text in commands), commands)
                                self.assertTrue(any(e == "item_completed" and "done" in text
                                                    for e, text in commands), commands)
                            self.assertTrue(
                                any(
                                    ("edited-for-steer" if queued else "righty-mobile-steer") in json.dumps(c["input"])
                                    for c in state.calls
                                )
                            )

                            # Start a new turn with @Tasker selected and verify streaming + plugin guidance
                            r_new = await client.post(
                                f"/api/threads/{tid}/turns",
                                headers=hdrs,
                                json={"text": "use tasker now", "botId": "tasker"},
                            )
                            self.assertEqual(r_new.status_code, 200, r_new.text)
                            new_turn_id = r_new.json()["turn"]["id"]
                            for _ in range(200):
                                if any(
                                    e == "turn_completed"
                                    and d.get("turn", {}).get("id") == new_turn_id
                                    for e, d in events
                                ):
                                    break
                                await asyncio.sleep(0.05)
                            self.assertTrue(any(e == "agent_delta" for e, _ in events))
                            self.assertTrue(
                                any(
                                    item.get("role") == "developer"
                                    and "Capabilities from the `Tasker` plugin"
                                    in str(item.get("content"))
                                    for item in state.calls[-1]["input"]
                                )
                            )

                            # Start a turn with multiple inline mentions and verify both plugins inject
                            inline_multi = "请 [@Tasker](plugin://tasker@righty) 调研，再让 [@Reviewer](plugin://reviewer@righty) 审核"
                            r_multi = await client.post(
                                f"/api/threads/{tid}/turns",
                                headers=hdrs,
                                json={"text": inline_multi, "botIds": ["tasker", "reviewer"]},
                            )
                            self.assertEqual(r_multi.status_code, 200, r_multi.text)
                            self.assertEqual(r_multi.json()["bots"], ["tasker", "reviewer"])
                            multi_turn_id = r_multi.json()["turn"]["id"]
                            for _ in range(200):
                                if any(
                                    e == "turn_completed"
                                    and d.get("turn", {}).get("id") == multi_turn_id
                                    for e, d in events
                                ):
                                    break
                                await asyncio.sleep(0.05)
                            multi_input = state.calls[-1]["input"]
                            multi_dump = json.dumps(multi_input, ensure_ascii=False)
                            self.assertIn(inline_multi, multi_dump)
                            self.assertTrue(
                                any(
                                    item.get("role") == "developer"
                                    and "Capabilities from the `Tasker` plugin"
                                    in str(item.get("content"))
                                    for item in multi_input
                                )
                            )
                            self.assertTrue(
                                any(
                                    item.get("role") == "developer"
                                    and "Capabilities from the `Reviewer` plugin"
                                    in str(item.get("content"))
                                    for item in multi_input
                                )
                            )

                            # A thread-only grant never authorizes starting a sibling.
                            listing = (await client.get("/api/threads")).json()
                            self.assertFalse(listing["projects"])
                            authorize_project(True)
                            created_project = await owner_rpc.call("project/create", {
                                "name": "Mobile QA", "roots": [{"path": str(project.resolve())}],
                                "idempotencyKey": "righty-project-qa",
                            })
                            listing = (await client.get("/api/threads")).json()
                            target = next(t for t in listing["projects"] if t["name"] == "Mobile QA")
                            png = base64.b64decode(
                                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="
                            )
                            attachments = []
                            for filename, content in [("test.png", png), ("report.txt", b"mobile QA")]:
                                uploaded = await client.post(
                                    "/api/attachments", content=content,
                                    headers={**hdrs, "X-File-Name": filename},
                                )
                                self.assertEqual(uploaded.status_code, 200)
                                attachments.append(uploaded.json()["id"])
                            create = {"targetId": target["id"], "text": "mobile-first-message",
                                      "attachmentIds": attachments,
                                      "clientUserMessageId": "mobile-qa", "sandbox": "danger-full-access",
                                      "cwd": "/not-authorized"}
                            self.assertEqual((await client.post("/api/threads", json=create)).status_code, 403)
                            bad = await client.post("/api/threads", headers=hdrs, json={**create, "targetId": "bad"})
                            self.assertEqual(bad.status_code, 403)
                            receipt = "/api/creations?messageId=mobile-qa"
                            self.assertEqual((await client.get(receipt)).json(), {"status": "unknown"})
                            response = await client.post("/api/threads", headers=hdrs, json=create)
                            self.assertEqual(response.status_code, 200, response.text)
                            new_id = response.json()["threadId"]
                            self.assertEqual((await client.get(receipt)).json(),
                                             {"status": "accepted", "threadId": new_id})
                            self.assertEqual((await client.get("/api/creations")).status_code, 400)
                            same = await client.post("/api/threads", headers=hdrs, json=create)
                            self.assertEqual(same.json(), response.json())
                            for _ in range(60):
                                res = await client.get(f"/api/threads/{new_id}?window=recent")
                                if "righty-ok" in res.text:
                                    break
                                await asyncio.sleep(0.1)
                            self.assertEqual(res.json()["mode"], "live")
                            self.assertIn("righty-ok", res.text)
                            self.assertIn("report.txt", res.text)
                            self.assertNotIn("/uploads/", res.json()["turns"][0]["items"][0]["text"])
                            first = res.json()["turns"][0]
                            message = next(i for i in first["items"] if i["type"] == "userMessage")
                            self.assertEqual(message["imageCount"], 1)
                            image = await client.get(f"/api/threads/{new_id}/image", params={
                                "turn": first["id"], "item": message["id"], "index": 0,
                            })
                            self.assertEqual(image.headers["content-type"], "image/png", image.text[:100])
                            self.assertEqual(image.content, png)
                            self.assertIn("input_image", str(state.calls[-1]["input"]))
                            info = await owner_rpc.call("thread/read", {"threadId": new_id})
                            self.assertEqual(info["thread"]["projectId"], created_project["project"]["id"])
                            grouped = (await client.get("/api/threads?view=projects")).json()
                            mobile = next(t for t in grouped["threads"] if t["id"] == new_id)
                            self.assertEqual(mobile["project"]["id"], target["group"])
                            self.assertEqual(Path(info["thread"]["cwd"]).resolve(), project.resolve())
                            self.assertTrue(any("mobile-first-message" in str(i) for i in state.calls[-1]["input"]))
                            # Join the phone-created conversation from a separate Mac client.
                            await owner_rpc.call("thread/resume", {"threadId": new_id})
                            async with client.stream("GET", f"/api/threads/{new_id}/events?window=recent") as stream:
                                async with asyncio.timeout(10):
                                    lines = stream.aiter_lines()
                                    async for line in lines:
                                        if line.startswith("data: "):
                                            self.assertEqual(json.loads(line[6:])["thread"]["id"], new_id)
                                            break
                                    followup = await owner_rpc.call("turn/start", {
                                        "threadId": new_id, "input": _text("continued-from-mac"),
                                    })
                                    next_turn = followup["turn"]["id"]
                                    observed = []
                                    kind = ""
                                    async for line in lines:
                                        if line.startswith("event: "):
                                            kind = line[7:]
                                        if line.startswith("data: "):
                                            data = json.loads(line[6:])
                                            if kind == "agent_delta" and data["turnId"] == next_turn:
                                                observed.append(data["delta"])
                                            if kind == "turn_completed" and data["turn"]["id"] == next_turn:
                                                break
                                    self.assertIn("righty-ok", "".join(observed))
                            authorize_project(False)
                            self.assertEqual((await client.post("/api/threads", headers=hdrs,
                                              json={**create, "clientUserMessageId": "different"})).status_code, 403)

                            # Revoke device and verify immediate 401
                            helper.stdin.write(f"revoke {dev_id}\n".encode())
                            async with asyncio.timeout(5):
                                while True:
                                    state_msg = json.loads(await helper.stdout.readline())
                                    if not state_msg["devices"] and not state_msg["ready"]:
                                        break
                            # Revoking the last LAN device closes the listener. Reopen it
                            # for pairing and verify that the old cookie is still denied.
                            helper.stdin.write(b"pair\n")
                            async with asyncio.timeout(5):
                                while True:
                                    restarted = json.loads(await helper.stdout.readline())
                                    if restarted["ready"] and restarted["code"]:
                                        break
                            async with httpx.AsyncClient(
                                base_url=restarted["url"], verify=ssl_ctx, trust_env=False,
                                cookies=client.cookies,
                            ) as reopened:
                                self.assertEqual((await reopened.get("/api/threads")).status_code, 401)
                        finally:
                            stop_sse.set()
                            sse_task.cancel()
                            with contextlib.suppress(asyncio.CancelledError, httpx.HTTPError):
                                await sse_task

    async def test_exclusive_stdio_owner_history_and_queue_flow(self) -> None:
        codex_exe = shutil.which("codex")
        if not codex_exe:
            self.skipTest("codex CLI not found in PATH")

        state = _FixtureState(private=True)
        with tempfile.TemporaryDirectory(dir="/tmp") as td, contextlib.ExitStack() as stack:
            root = Path(td).resolve()
            api = ThreadingHTTPServer(("127.0.0.1", 0), _make_handler(state))
            threading.Thread(target=api.serve_forever, daemon=True).start()
            stack.callback(api.server_close)
            stack.callback(api.shutdown)
            stack.callback(state.go.set)

            home, project = _setup_fixture_home(root, api.server_port)
            env = {
                "PATH": os.environ["PATH"],
                "CODEX_HOME": str(home),
                "HOME": str(root),
                "RUST_LOG": "off",
                "USER": "righty-e2e-hist",
            }
            owner_proc = await asyncio.to_thread(
                subprocess.Popen,
                [codex_exe, "app-server", "--listen", "stdio://"],
                cwd=project,
                env=env,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
            )
            stack.callback(_stop_proc, owner_proc)
            owner = _StdioJsonRpc(owner_proc)

            other_sock = root / "other.sock"
            other_proc = await asyncio.to_thread(
                subprocess.Popen,
                [codex_exe, "app-server", "--listen", f"unix://{other_sock}"],
                cwd=project,
                env=env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
            )
            stack.callback(_stop_proc, other_proc)
            _wait_socket(other_sock, other_proc)

            tid = owner.call(
                "thread/start",
                {
                    "cwd": str(project),
                    "approvalPolicy": "untrusted",
                    "sandbox": "read-only",
                    "modelProvider": "lab",
                },
            )["thread"]["id"]
            run_id = owner.call("turn/start", {"threadId": tid, "input": _text("private-start")})[
                "turn"
            ]["id"]
            self.assertTrue(state.incoming.wait(10.0))

            async with _serve_bridge(root, home, project, other_sock, tid) as fixture:
                code, authorize_project, cert, port, reconnect, helper = fixture
                ssl_ctx = ssl.create_default_context(cafile=str(cert))
                async with httpx.AsyncClient(
                    base_url=f"https://127.0.0.1:{port}",
                    verify=ssl_ctx, trust_env=False,
                    timeout=15.0,
                ) as client:
                    pr = await client.post(
                        "/api/pair/exchange",
                        json={"code": code, "deviceName": "HistPhone"},
                    )
                    self.assertEqual(pr.status_code, 200)
                    hdrs = {"X-CSRF-Token": pr.json()["csrfToken"]}

                    # History mode must NOT steal lock or error with "active writer"
                    snap = (await client.get(f"/api/threads/{tid}")).json()
                    self.assertEqual(snap["mode"], "history")
                    self.assertFalse(snap["capabilities"]["canSteer"])
                    self.assertFalse(snap["capabilities"]["canStartTurn"])
                    self.assertFalse(snap["capabilities"]["canApprove"])

                    # Steer & start refused
                    self.assertEqual(
                        (
                            await client.post(
                                f"/api/threads/{tid}/steer",
                                headers=hdrs,
                                json={"text": "nope", "expectedTurnId": run_id},
                            )
                        ).status_code,
                        409,
                    )
                    self.assertEqual(
                        (
                            await client.post(
                                f"/api/threads/{tid}/turns",
                                headers=hdrs,
                                json={"text": "nope"},
                            )
                        ).status_code,
                        409,
                    )

                    # Enqueue two items (one legacy @Tasker, one inline multi-bot), edit multi-bot, withdraw third
                    q1 = await client.post(
                        f"/api/threads/{tid}/continue",
                        headers=hdrs,
                        json={
                            "text": "keep-queued-tasker",
                            "clientUserMessageId": "cid-q1",
                            "botId": "tasker",
                        },
                    )
                    self.assertEqual(q1.status_code, 200, q1.text)
                    self.assertEqual(q1.json()["disposition"], "desktop")

                    q_multi_text = "先让 [@Tasker](plugin://tasker@righty) 准备，再请 [@Reviewer](plugin://reviewer@righty) 检查"
                    q_multi = await client.post(
                        f"/api/threads/{tid}/queue",
                        headers=hdrs,
                        json={
                            "text": q_multi_text,
                            "botIds": ["tasker", "reviewer"],
                            "clientUserMessageId": "cid-q-multi",
                        },
                    )
                    self.assertEqual(q_multi.status_code, 200, q_multi.text)
                    q_multi_sub = q_multi.json()["queuedSubmission"]
                    q_multi_id = q_multi_sub["id"]
                    self.assertEqual(q_multi_sub["editText"], "先让 @Tasker 准备，再请 @Reviewer 检查")
                    self.assertEqual([m["id"] for m in q_multi_sub["editMentions"]], ["tasker", "reviewer"])
                    self.assertEqual([m["botId"] for m in q_multi_sub["mentions"]], ["tasker", "reviewer"])

                    r_steer_q = await client.post(
                        f"/api/threads/{tid}/queue/{q_multi_id}/steer",
                        headers=hdrs,
                        json={"revision": q_multi_sub["revision"], "expectedTurnId": run_id},
                    )
                    self.assertEqual(r_steer_q.status_code, 400, r_steer_q.text)
                    self.assertEqual(r_steer_q.json()["error"], "bot_requires_new_turn_or_queue")

                    edited_multi_text = "请 [@Reviewer](plugin://reviewer@righty) 和 [@Tasker](plugin://tasker@righty) 复核 queue-multi-edited"
                    q_multi_edit = await client.post(
                        f"/api/threads/{tid}/queue/{q_multi_id}/edit",
                        headers=hdrs,
                        json={
                            "text": edited_multi_text,
                            "botIds": ["reviewer", "tasker"],
                            "revision": q_multi_sub["revision"],
                        },
                    )
                    self.assertEqual(q_multi_edit.status_code, 200, q_multi_edit.text)
                    updated_q = next(x for x in q_multi_edit.json()["queue"] if x["id"] == q_multi_id)
                    self.assertEqual(updated_q["editText"], "请 @Reviewer 和 @Tasker 复核 queue-multi-edited")
                    self.assertEqual([m["id"] for m in updated_q["editMentions"]], ["reviewer", "tasker"])

                    q2 = await client.post(
                        f"/api/threads/{tid}/queue",
                        headers=hdrs,
                        json={
                            "text": "withdraw-this-msg",
                            "clientUserMessageId": "cid-q2",
                        },
                    )
                    self.assertEqual(q2.status_code, 200)
                    q2_id = q2.json()["queuedSubmission"]["id"]

                    r_del = await client.delete(
                        f"/api/threads/{tid}/queue/{q2_id}",
                        headers=hdrs,
                    )
                    self.assertEqual(r_del.status_code, 200)

                    # While this private thread is blocked, B must complete independently.
                    authorize_project(True)
                    target = (await client.get("/api/threads?view=projects")).json()["projects"][0]
                    parallel = await client.post("/api/threads", headers=hdrs, json={
                        "text": "parallel-mobile", "targetId": target["id"],
                        "clientUserMessageId": "cid-independent",
                    })
                    other_id = parallel.json()["threadId"]
                    for _ in range(50):
                        other = await client.get(f"/api/threads/{other_id}?window=recent")
                        if "righty-ok" in other.text:
                            break
                        await asyncio.sleep(0.05)
                    self.assertIn("righty-ok", other.text)
                    self.assertFalse(state.go.is_set())

                    # Release owner turn and decline approval so owner consumes q1 next!
                    state.go.set()
                    req = owner.wait_event(
                        lambda m: m.get("method") == "item/commandExecution/requestApproval"
                    )
                    owner.send({"id": req["id"], "result": {"decision": "decline"}})
                    first_done = owner.wait_event(
                        lambda m: (
                            m.get("method") == "turn/completed"
                            and m["params"]["turn"]["id"] == run_id
                        )
                    )
                    self.assertEqual(first_done["params"]["turn"]["status"], "completed")

                    second_done = owner.wait_event(
                        lambda m: (
                            m.get("method") == "turn/completed"
                            and m["params"]["turn"]["id"] != run_id
                        )
                    )
                    self.assertEqual(second_done["params"]["turn"]["status"], "completed")

                    third_done = owner.wait_event(
                        lambda m: (
                            m.get("method") == "turn/completed"
                            and m["params"]["turn"]["id"] not in (run_id, second_done["params"]["turn"]["id"])
                        )
                    )
                    self.assertEqual(third_done["params"]["turn"]["status"], "completed")

                    all_inputs = json.dumps([c["input"] for c in state.calls], ensure_ascii=False)
                    self.assertIn("keep-queued-tasker", all_inputs)
                    self.assertIn("queue-multi-edited", all_inputs)
                    self.assertIn("Capabilities from the `Tasker` plugin", all_inputs)
                    self.assertIn("Capabilities from the `Reviewer` plugin", all_inputs)
                    self.assertNotIn("withdraw-this-msg", all_inputs)
                    self.assertEqual(owner.call("thread/queue/list", {"threadId": tid})["data"], [])

                    # Once the private owner exits, the same history thread can be
                    # continued on explicit send without queuing or changing IDs.
                    catalog = (await client.get(f"/api/threads/{tid}/models")).json()["models"]
                    self.assertTrue(catalog)
                    model = next((m for m in catalog if m["id"] == "gpt-5.4"), catalog[0])
                    selection = {"model": model["id"], "effort": (model["efforts"] or [None])[0],
                                 "serviceTier": None}
                    await asyncio.to_thread(_stop_proc, owner_proc)
                    resumed = await client.post(f"/api/threads/{tid}/continue", headers=hdrs, json={
                        "text": "continue-idle-history", "clientUserMessageId": "cid-resume", "settings": selection,
                    })
                    self.assertEqual(resumed.status_code, 200, resumed.text)
                    self.assertEqual(resumed.json()["disposition"], "started")
                    snapshot = (await client.get(f"/api/threads/{tid}")).json()
                    self.assertEqual(snapshot["mode"], "live")
                    self.assertEqual(snapshot["settings"]["model"], selection["model"])
                    self.assertEqual(snapshot["settings"]["effort"], selection["effort"])


if __name__ == "__main__":
    unittest.main()
