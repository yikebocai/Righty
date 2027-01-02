"""Isolated black-box checks for the packaged helper. No personal data or network required."""
import asyncio
import contextlib
import hashlib
import json
import os
from pathlib import Path
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import unittest
from urllib.parse import urlsplit

import httpx
import websockets

BRIDGE = os.getenv("RIGHTY_TEST_BRIDGE")
HOST = "mobile.example.test"
PREVIEW = "righty-preview-1.example.test"
HEADERS = {"X-Forwarded-Proto": "https", "CF-Connecting-IP": "127.0.0.1"}
TID = "11111111-1111-4111-8111-111111111111"
API = "/api/threads/" + TID


class Fixture:
    def __init__(self, root, count):
        self.full_reads = 0
        self.methods = []
        self.project = root / "project"
        self.project.mkdir(exist_ok=True)
        (self.project / "note.md").write_text("# Righty QA\n\n|a|b|\n|---|---|\n|1|2|")
        (self.project / "page.html").write_text("<h1>Preview test</h1>")
        self.thread = dict(id=TID, name="Righty QA", cwd=str(self.project), preview="mobile",
                           createdAt=1, updatedAt=2, status={"type": "notLoaded"})
        self.turns = [
            dict(id=f"turn-{i}", status="completed", items=[
                dict(id=f"item-{i}", type="agentMessage", text=(
                    "[Note](note.md) [Page](page.html)" if i == count-1 else "Testing " * 512
                ))]) for i in range(count)
        ]
        self.by_id = {t["id"]: t for t in self.turns}

    def respond(self, method, p):
        self.methods.append(method)
        if method == "thread/read":
            if p.get("includeTurns"):
                self.full_reads += 1
                return {"thread": dict(self.thread, turns=self.turns)}
            return {"thread": self.thread}
        if method == "thread/list":
            return {"data": [self.thread], "nextCursor": None}
        if method == "thread/turns/list":
            start = int(p.get("cursor") or 0)
            end = start + p["limit"]
            data = self.turns[::-1][start:end]
            return {"data": data, "nextCursor": str(end) if end < len(self.turns) else None}
        if method in ("thread/items/list", "thread/items/read"):
            turn = self.by_id[p["turnId"]]
            entries = turn["items"][::-1]
            if anchor := p.get("cursor"):
                entries = entries[1 + next(i for i, e in enumerate(entries) if e["id"] == anchor["itemId"]):]
            limit = p.get("limit", len(entries))
            return {"data": [{"turnId": turn["id"], "item": i} for i in entries[:limit]],
                    "nextCursor": "next" if len(entries) > limit else None}
        return {"data": [], "nextCursor": None}

    async def handle(self, ws):
        with contextlib.suppress(websockets.ConnectionClosed):
            await self.session(ws)

    async def session(self, ws):
        async for raw in ws:
            req = json.loads(raw)
            if "id" in req:
                result = self.respond(req["method"], req.get("params", {}))
                await ws.send(json.dumps({"id": req["id"], "result": result}))


@contextlib.asynccontextmanager
async def serve(root, binary, count=31, remote=True):
    fixture = Fixture(root, count)
    base = root / ".local/state/righty-mobile"
    base.mkdir(parents=True, exist_ok=True)
    (base / "allowlist.json").write_text(json.dumps({"cwds": [str(fixture.project)]}))
    home = root / ".codex"
    path = home / "app-server-control/app-server-control.sock"
    path.parent.mkdir(parents=True, exist_ok=True)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    if remote:
        config = root / ".config/righty/mobile.json"
        config.parent.mkdir(parents=True, exist_ok=True)
        config.write_text(json.dumps(dict(hostname=HOST, previewHosts=[PREVIEW], previewPort=port)))
    async with websockets.unix_serve(fixture.handle, str(path)):
        proc = await asyncio.create_subprocess_exec(
            str(Path(binary).resolve()), cwd=root, stdin=-1, stdout=-1,
            env={"HOME": str(root), "CODEX_HOME": str(home), "PATH": "/usr/bin:/bin:/usr/sbin",
                 "RIGHTY_NO_AUTOSTART": "1"},
        )
        try:
            proc.stdin.write(b"network localhost\npair\n")
            async with asyncio.timeout(15):
                while True:
                    line = await proc.stdout.readline()
                    if not line:
                        raise RuntimeError("bridge exited before ready")
                    info = json.loads(line)
                    if info["connected"] and info["code"]:
                        break
            yield fixture, base / "managed", port, info, proc
        finally:
            proc.stdin.close()
            try:
                await asyncio.wait_for(proc.wait(), 5)
            except TimeoutError:
                proc.kill()
                await proc.wait()


def client(base):
    return httpx.AsyncClient(base_url=f"http://{HOST}", headers={**HEADERS, "Origin": f"https://{HOST}"},
                             transport=httpx.AsyncHTTPTransport(uds=str(base / "remote.sock")), timeout=15)


async def pair(c, info):
    response = await c.post("/api/pair/exchange", json={"code": info["code"]})
    response.raise_for_status()
    c.headers["Cookie"] = response.headers["set-cookie"].split(";")[0]
    c.headers["X-CSRF-Token"] = response.json()["csrfToken"]


SITE = """
import asyncio, websockets, http
async def echo(ws):
    async for message in ws:
        await ws.send(message)
def page(conn, req):
    if 'Upgrade' not in req.headers:
        return conn.respond(http.HTTPStatus.OK, 'Righty preview')
async def main():
    async with websockets.serve(echo,'127.0.0.1',0,subprotocols=['vite-hmr'],process_request=page) as server:
        print(server.sockets[0].getsockname()[1], flush=True)
        await asyncio.Future()
asyncio.run(main())
"""


@unittest.skipUnless(BRIDGE, "set RIGHTY_TEST_BRIDGE to the managed executable")
class BinaryTests(unittest.IsolatedAsyncioTestCase):
    async def test_multi_bot_queue_and_edit(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (fixture, base, _, info, _), client(base) as c:
                await pair(c, info)
                queue = []
                fallback = fixture.respond

                def respond(method, params):
                    if method == "plugin/installed":
                        plugins = [{"name": name.lower(), "enabled": True, "interface": {"displayName": name}}
                                   for name in ("Coder", "Reviewer")]
                        return {"marketplaces": [{"name": "righty", "plugins": plugins}]}
                    if method == "thread/queue/list":
                        return {"data": queue}
                    if method == "thread/queue/add":
                        queue.append(dict(params, id="queued"))
                        return {"queuedSubmission": queue[-1]}
                    if method == "thread/queue/update":
                        queue[-1]["input"] = params["input"]
                        return {}
                    return fallback(method, params)

                fixture.respond = respond
                coder = "[@Coder](plugin://coder@righty)"
                reviewer = "[@Reviewer](plugin://reviewer@righty)"
                text = f"🚀让 {coder} 写，让 {reviewer} 审，再由 {coder} 改。"
                path = API + "/queue"
                payload = {"text": text, "botIds": ["coder", "reviewer"], "botId": "coder"}
                invalid = await c.post(path, json={**payload, "botIds": ["coder", "disabled"]})
                self.assertEqual(invalid.status_code, 400)
                self.assertFalse(queue)
                result = (await c.post(path, json=payload)).raise_for_status().json()["queue"][0]
                self.assertEqual(queue[0]["input"][0]["text"], text)
                self.assertEqual([x["name"] for x in queue[0]["input"][1:]], ["Coder", "Reviewer"])
                self.assertEqual([m["id"] for m in result["editMentions"]], ["coder", "reviewer", "coder"])
                self.assertNotIn("plugin://", result["editText"])
                update = {"text": f"请 {reviewer} 审核", "botIds": ["reviewer"], "revision": result["revision"]}
                updated = (await c.post(path + "/queued/edit", json=update)).raise_for_status().json()["queue"][0]
                self.assertEqual(updated["editText"], "请 @Reviewer 审核")
                self.assertEqual([x["name"] for x in queue[0]["input"][1:]], ["Reviewer"])
                clear = {"text": f"示例 {coder}", "botIds": [], "revision": updated["revision"]}
                (await c.post(path + "/queued/edit", json=clear)).raise_for_status()
                self.assertEqual(len(queue[0]["input"]), 1)
                self.assertEqual(queue[0]["input"][0]["text"], clear["text"])

    async def test_remote_origin_and_pair_limits(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (_, base, _, info, _), client(base) as c:
                self.assertEqual((await c.get("/api/health")).json(), {"ok": True})
                for headers, status in [
                    ({"Host": "other.test"}, 421),
                    ({"X-Forwarded-Proto": "http"}, 403),
                    ({"CF-Connecting-IP": "invalid"}, 403),
                    ({"Authorization": "Bearer invalid"}, 403),
                ]:
                    self.assertEqual((await c.get("/api/health", headers=headers)).status_code, status)
                exchange = "/api/pair/exchange"
                for _ in range(5):
                    self.assertEqual((await c.post(exchange, json={"code": "invalid"})).status_code, 401)
                self.assertEqual((await c.post(exchange, json={"code": info["code"]})).status_code, 429)
                c.headers["CF-Connecting-IP"] = "192.0.2.1"
                await pair(c, info)
                self.assertEqual((await c.get(API, headers={"Sec-Fetch-Site": "cross-site"})).status_code, 403)
                denied = await c.post("/api/auth/logout", headers={"X-CSRF-Token": "invalid"})
                self.assertEqual(denied.status_code, 403)
                self.assertEqual((await c.get(API)).status_code, 200)

    async def test_project_permissions_are_rechecked(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (fixture, base, _, info, _), client(base) as c:
                await pair(c, info)
                rules = base.parent / "allowlist.json"
                (Path(d) / ".codex/config.toml").write_text(
                    f'[projects."{fixture.project}"]\ntrust_level = "trusted"\n'
                )
                self.assertEqual((await c.get(API)).status_code, 200)
                for data in ["{}", "{", json.dumps({"cwds": [d]})]:
                    rules.write_text(data)
                    self.assertEqual((await c.get(API)).status_code, 403)
                    self.assertEqual((await c.get("/api/threads")).json()["threads"], [])
                rules.write_text(json.dumps({"thread_ids": [TID]}))
                self.assertEqual((await c.get(API)).status_code, 200)
                rules.unlink()
                self.assertEqual((await c.get(API)).status_code, 200)
                self.assertNotIn("thread/resume", fixture.methods)

    async def test_desktop_activity_follows_recording_without_resume(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (fixture, base, _, info, _), client(base) as c:
                await pair(c, info)
                log = Path(d) / ".codex/sessions" / f"rollout-qa-{TID}.jsonl"
                log.parent.mkdir()
                fixture.thread.update(path=str(log), updatedAt=int(time.time()))
                for kind, age, expected in [
                    ("task_started", 360, {}),
                    ("task_started", 90, {TID: "waiting"}),
                    ("task_started", 0, {TID: "running"}),
                    ("task_complete", 0, {}),
                ]:
                    stamp = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - age))
                    with log.open("a") as stream:
                        stream.write(json.dumps({"timestamp": stamp, "type": "event_msg",
                                                 "payload": {"type": kind}}) + "\n")
                    activity = (await c.get("/api/activity")).raise_for_status().json()
                    self.assertEqual(activity["activity"], expected)
                    self.assertEqual(activity["liveThreadIds"], [])
                self.assertNotIn("thread/resume", fixture.methods)

    async def test_tunnel_files_and_hmr(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (fixture, base, port, info, _), client(base) as c:
                self.assertEqual((await c.get(API)).status_code, 401)
                self.assertEqual((await c.post("/api/pair/exchange", json={"code": info["code"]},
                                               headers={"Origin": "https://other.test"})).status_code, 403)
                await pair(c, info)
                record = base / ("remote-" + hashlib.sha256(HOST.encode()).hexdigest() + ".json")
                token = c.headers["Cookie"].split("=", 1)[1]
                self.assertNotIn(token, record.read_text())
                self.assertEqual(json.loads(record.read_text())["devices"][0]["token_hash"],
                                 hashlib.sha256(token.encode()).hexdigest())
                page = (await c.get(API + "?window=recent")).raise_for_status().json()
                latest = page["turns"][-1]["items"][-1]
                ids = []
                while True:
                    ids = [t["id"] for t in page["turns"]] + ids
                    if not page["older"]:
                        break
                    page = (await c.get(API, params={"before": page["older"]})).raise_for_status().json()
                self.assertEqual(ids, list(fixture.by_id))
                self.assertEqual(len(latest["files"]), 2)
                for f in latest["files"]:
                    query = dict(turn="turn-30", item="item-30", ref=f["ref"])
                    r = await c.get(API + "/file", params=query)
                    self.assertEqual(r.status_code, 200, r.text[:200])
                    self.assertIn("Righty QA" if "md" in f["name"] else "Preview test", r.text)
                    query["ref"] = "foreign"
                    self.assertNotEqual((await c.get(API + "/file", params=query)).status_code, 200)
                self.assertEqual(fixture.full_reads, 0)
                proc = await asyncio.create_subprocess_exec(sys.executable, "-c", SITE, cwd=fixture.project, stdout=-1)
                try:
                    site = int(await asyncio.wait_for(proc.stdout.readline(), 5))
                    async def preview(action, **kwargs):
                        r = await c.post(API + "/web-preview", json=dict(action=action, **kwargs))
                        self.assertEqual(r.status_code, 200, r.text[:200])
                        return r.json()
                    sites = (await preview("list"))["sites"]
                    self.assertIn(site, [s["port"] for s in sites])
                    lease = await preview("proxy", ref=next(s["ref"] for s in sites if s["port"] == site))
                    token = urlsplit(lease["url"]).fragment
                    origin = "https://" + PREVIEW
                    async with httpx.AsyncClient(base_url=f"http://127.0.0.1:{port}", trust_env=False,
                                                 headers={**HEADERS, "Host": PREVIEW, "Origin": origin}) as p:
                        self.assertEqual((await p.get("/", headers={"Host": HOST})).status_code, 421)
                        redeem = "/.righty-preview/redeem"
                        r = (await p.post(redeem, content=token)).raise_for_status()
                        cookie = r.headers["set-cookie"].split(";")[0]
                        p.headers["Cookie"] = cookie
                        self.assertNotEqual((await p.post(redeem, content=token)).status_code, 200)
                        self.assertEqual((await p.get("/")).text.strip(), "Righty preview")
                        async with websockets.connect(f"ws://{PREVIEW}/", host="127.0.0.1", port=port,
                                proxy=None, origin=origin, additional_headers={**HEADERS, "Cookie": cookie},
                                subprotocols=["vite-hmr"]) as ws:
                            self.assertEqual(ws.subprotocol, "vite-hmr")
                            await ws.send("update")
                            self.assertEqual(await asyncio.wait_for(ws.recv(), 3), "update")
                        await preview("release", session=lease["session"])
                        self.assertNotEqual((await p.get("/")).status_code, 200)
                finally:
                    proc.terminate()
                    await proc.wait()
                (await c.post("/api/auth/logout", json={})).raise_for_status()
                self.assertEqual((await c.get(API)).status_code, 401)


    @unittest.skipUnless(os.getenv("RIGHTY_TEST_VITE"), "optional local Vite installation")
    async def test_vite_hot_update(self):
        import re
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (fixture, base, port, info, _), client(base) as c:
                await pair(c, info)
                (fixture.project / "index.html").write_text('<link rel="stylesheet" href="/app.css"><h1>QA</h1>')
                css = fixture.project / "app.css"
                css.write_text("h1 {color: green}")
                with socket.socket() as s:
                    s.bind(("127.0.0.1", 0))
                    dev = s.getsockname()[1]
                proc = await asyncio.create_subprocess_exec(
                    str(Path(os.environ["RIGHTY_TEST_VITE"]).resolve()),
                    "--host", "127.0.0.1", "--port", str(dev), "--strictPort",
                    cwd=fixture.project, stdout=-1,
                )
                try:
                    async with asyncio.timeout(12):
                        while line := await proc.stdout.readline():
                            if b"Local:" in line or b"127.0.0.1:" in line:
                                break
                    endpoint = API + "/web-preview"
                    sites = (await c.post(endpoint, json={"action": "list"})).raise_for_status().json()["sites"]
                    self.assertIn(dev, [s["port"] for s in sites])
                    ref = next(s["ref"] for s in sites if s["port"] == dev)
                    lease = (await c.post(endpoint, json={"action": "proxy", "ref": ref})).raise_for_status().json()
                    token = urlsplit(lease["url"]).fragment
                    origin = "https://" + PREVIEW
                    async with httpx.AsyncClient(base_url=f"http://127.0.0.1:{port}", trust_env=False,
                                                 headers={**HEADERS, "Host": PREVIEW, "Origin": origin}) as p:
                        r = (await p.post("/.righty-preview/redeem", content=token)).raise_for_status()
                        cookie = r.headers["set-cookie"].split(";")[0]
                        p.headers["Cookie"] = cookie
                        self.assertIn("<h1>QA</h1>", (await p.get("/")).raise_for_status().text)
                        script = (await p.get("/@vite/client")).raise_for_status().text
                        ws_token = re.search(r'const wsToken\s*=\s*"([^"]+)"', script)[1]
                        async with websockets.connect(f"ws://{PREVIEW}/?token={ws_token}",
                                host="127.0.0.1", port=port, proxy=None, origin=origin,
                                additional_headers={**HEADERS, "Cookie": cookie}, subprotocols=["vite-hmr"]) as ws:
                            self.assertEqual(json.loads(await asyncio.wait_for(ws.recv(), 5))["type"], "connected")
                            self.assertIn("green", (await p.get("/app.css")).raise_for_status().text)
                            css.write_text("h1 {color: purple}")
                            event = json.loads(await asyncio.wait_for(ws.recv(), 6))
                            self.assertEqual(event["type"], "update")
                            self.assertEqual(event["updates"][0]["path"], "/app.css")
                            self.assertIn("purple", (await p.get("/app.css")).raise_for_status().text)
                finally:
                    if proc.returncode is None:
                        proc.terminate()
                    await proc.wait()

    async def test_long_turn(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE, count=1) as (fixture, base, _, info, _), client(base) as c:
                await pair(c, info)
                log = Path(d) / ".codex/sessions" / f"rollout-test-{TID}.jsonl"
                log.parent.mkdir()
                with log.open("wb") as f:
                    f.truncate(9 * 1024 * 1024)
                fixture.thread["path"] = str(log)
                items = [dict(id=str(i), type="agentMessage", text="hello") for i in range(180)]
                fixture.turns[0]["items"] = items
                result = []
                params = {"window": "recent"}
                for _ in range(4):
                    page = (await c.get(API, params=params)).raise_for_status().json()
                    result = [i["id"] for i in page["turns"][0]["items"]] + result
                    if not page["older"]:
                        break
                    params["before"] = page["older"]
                    items.append(dict(id="later", type="agentMessage", text="during pagination"))
                self.assertEqual(result, [str(i) for i in range(180)])
                self.assertIn("thread/items/list", fixture.methods)
                self.assertEqual(fixture.full_reads, 0)

    async def test_pairing_survives_restart_and_revocation(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as d:
            async with serve(Path(d), BRIDGE) as (_, base, _, info, _), client(base) as c:
                await pair(c, info)
                headers = {key: c.headers[key] for key in ("Cookie", "X-CSRF-Token")}
                replay = await c.post("/api/pair/exchange", json={"code": info["code"]})
                self.assertEqual(replay.status_code, 401)
            async with serve(Path(d), BRIDGE) as (_, base, _, _, _), client(base) as c:
                self.assertEqual((await c.get(API, headers=headers)).status_code, 200)
                (await c.post("/api/auth/logout", headers=headers, json={})).raise_for_status()
            async with serve(Path(d), BRIDGE) as (_, base, _, _, _), client(base) as c:
                self.assertEqual((await c.get(API, headers=headers)).status_code, 401)


async def bench(binary):
    """Local synthetic model, 1,000 turns. Sample RSS of the helper and packaging parent."""
    with tempfile.TemporaryDirectory(dir="/tmp") as d:
        start = time.perf_counter()
        async with serve(Path(d), binary, count=1000) as (fixture, base, _, info, proc), client(base) as c:
            ready = 1000 * (time.perf_counter() - start)
            await pair(c, info)
            samples = []

            async def sample():
                while True:
                    ps = await asyncio.create_subprocess_exec("ps", "-axo", "pid=,ppid=,rss=", stdout=-1)
                    data, _ = await ps.communicate()
                    rss = sum(int(r) for pid, parent, r in map(bytes.split, data.splitlines())
                              if proc.pid in (int(pid), int(parent)))
                    samples.append(rss / 1024)
                    await asyncio.sleep(.015)

            sampler = asyncio.create_task(sample())
            try:
                timings = []
                for _ in range(31):
                    start = time.perf_counter()
                    async with c.stream("GET", API + "/events?window=recent") as stream:
                        stream.raise_for_status()
                        async for line in stream.aiter_lines():
                            if line.startswith("data:"):
                                page = json.loads(line[5:])
                                assert page["turns"][-1]["id"] == "turn-999"
                                assert len(page["turns"]) == 12
                                timings.append(1000 * (time.perf_counter() - start))
                                break
                await asyncio.sleep(.2)
            finally:
                sampler.cancel()
                with contextlib.suppress(asyncio.CancelledError):
                    await sampler
            print(f"1,000 turns, ready {ready:.0f} ms, SSE n=30 p50 {statistics.median(timings[1:]):.2f} ms, "
                  f"p95 {sorted(timings[1:])[28]:.2f} ms, RSS observed max {max(samples):.1f} MiB, "
                  f"final {samples[-1]:.1f} MiB, full reads {fixture.full_reads}/31")


if __name__ == "__main__":
    if sys.argv[1:] == ["--bench"]:
        asyncio.run(bench(BRIDGE))
    else:
        unittest.main()
