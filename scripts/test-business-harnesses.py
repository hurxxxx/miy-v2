"""Run from a disposable app checkout with a temporary home, without model credentials.

Only exercises client-side tool registration and invocation. No model turn
is created in Codex. Claude Code and Gemini CLI use deterministic loopback fixtures.
"""
import argparse
import contextlib
import http.server
import json
import os
import re
import signal
import socket
import sys
import tempfile
import uuid
import subprocess
import threading
from pathlib import Path


class Scenario:
    """Deterministic tool instructions with no model or outside data."""
    def __init__(self, business, params):
        self.params = params
        self.tools = ["get_record","prepare_change","commit_change","get_operation_status"] if business else ["get_cli_help","search_business_catalog"]
        self.steps = 0
        self.command = "Read the MIY business guide."
        if business:
            self.command = "Read the sample record. Change its quantity to 7 and confirm it."
            self.update = {"connectionId":params["connectionId"],"operation":"update",
                           "input":{"id":params["input"]["id"],"revision":1,
                                    "requestId":str(uuid.uuid4()),"values":{"quantity":7}}}

    def next(self, replies):
        if len(replies) != self.steps:
            raise RuntimeError("Unexpected fixture conversation")
        if replies:
            last = json.dumps(replies[-1]).replace("\\","")
            previous = self.tools[self.steps-1]
            assert "private_note" not in last and "internal_note" not in last
            if previous == "get_cli_help":
                assert "src/business.json" in last and "miy app import" in last
            elif previous == "search_business_catalog":
                assert "containsBusinessData" in last and "parts" in last
                assert "Sample" not in last and "contractHash" in last
                assert "inventory" in last and "planning" not in last, "wrong profile for developer MCP"
                assert re.search(r'"total"\s*:\s*1\b', last), "expected exactly one delegated app"
            elif previous == "get_record":
                assert "Sample" in last and self.params["input"]["id"] in last
            elif previous == "prepare_change":
                match = re.search(r'"changeId"\s*:\s*"([a-f0-9-]{36})"',last)
                assert match and "prepared" in last and self.update["input"]["requestId"] in last
                self.commit = {**self.update, "changeId":match.group(1)}
            else:
                assert "succeeded" in last and self.update["input"]["requestId"] in last
        if self.steps >= len(self.tools):
            return None
        tool = self.tools[self.steps]
        self.steps += 1
        if tool == "search_business_catalog":
            return tool, {"query":"부품"}
        return tool, (self.params if self.steps == 1 else self.commit if tool == "commit_change" else self.update)


def codex(business, params):
    process = subprocess.Popen(["codex", "app-server"], encoding="utf8", stdin=subprocess.PIPE,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, start_new_session=True)
    count = 0
    def send(value):
        process.stdin.write(json.dumps(value) + "\n")
        process.stdin.flush()
    def call(method, args):
        nonlocal count
        count += 1
        send({"id":count,"method":method,"params":args})
        for line in process.stdout:
            value = json.loads(line)
            if value.get("id") == count:
                if "error" in value:
                    raise RuntimeError(f"{method} RPC error {value['error']['code']}")
                return value["result"]
            if "id" in value:
                raise RuntimeError("unexpected server-initiated request")
        raise RuntimeError("client closed the transport")
    try:
        call("initialize", {"clientInfo":{"name":"miy-fixture","version":"1.0.0"},
                            "capabilities":{"experimentalApi":True}})
        send({"method":"initialized"})
        reply=call("thread/start", {"cwd":str(Path.cwd()),"ephemeral":True})
        thread=reply["thread"]["id"]
        hosts=call("mcpServerStatus/list", {"threadId":thread,"detail":"full"})
        server = "miy_business" if business else "miy_app"
        scenario = Scenario(business, params)
        assert {s["name"] for s in hosts["data"] if s["name"].startswith("miy_")} == {server}
        target=next(s for s in hosts["data"] if s["name"]==server)
        names=set(target["tools"])
        developer = {"search_business_catalog","request_production_review","get_cli_help"}
        data = {"commit_change","prepare_change","get_record","search_records"}
        assert (data if business else developer) <= names
        assert not names.intersection(developer if business else data)
        replies=[]
        while todo := scenario.next(replies):
            tool,args = todo
            reply=call("mcpServer/tool/call",{"threadId":thread,"server":server,"tool":tool,"arguments":args})
            assert not reply.get("isError"), "incorrect tool response"
            replies.append(reply)
        print(f"PASS Codex app-server discovered {len(names)} {server} tools and invoked {scenario.tools}")
    finally:
        process.stdin.close()
        with contextlib.suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGTERM)
        process.wait(timeout=10)


def main():
    root = Path(os.environ["HOME"]).resolve().parent
    assert (root / "home").is_dir() and Path.cwd().resolve().parent == root
    assert (Path.cwd() / ".mcp.json").is_file()
    parser = argparse.ArgumentParser()
    assert {name for _, name in socket.if_nameindex()} == {"lo"}, "requires loopback-only network namespace"
    parser.add_argument("client",choices=("codex","claude","gemini"))
    parser.add_argument("--business", action="store_true")
    args = parser.parse_args()
    signal.signal(signal.SIGALRM, lambda *_: (_ for _ in ()).throw(TimeoutError("harness timeout")))
    signal.alarm(50)
    params = json.load(sys.stdin) if args.business else {"topic":"business"}
    {"codex":codex,"claude":claude,"gemini":gemini}[args.client](args.business,params)


def gemini(business, params):
    target = "miy_business" if business else "miy_app"
    other = "miy_app" if business else "miy_business"
    result = subprocess.run(["gemini","mcp","list"], capture_output=True, text=True, timeout=35)
    status = result.stdout + result.stderr
    assert result.returncode == 0 and other not in status
    assert any(target in line and "Connected" in line for line in status.splitlines()), "Gemini MCP not connected"
    observed = set()
    scenario = Scenario(business, params)
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,*args):
            pass
        def answer(self,value,stream=False):
            data=json.dumps(value)
            data=(("data: "+data+"\n\n") if stream else data).encode()
            self.send_response(200)
            self.send_header("content-type","text/event-stream" if stream else "application/json")
            self.send_header("content-length",str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.answer({})

        def do_POST(self):
            request=json.loads(self.rfile.read(int(self.headers.get("content-length",0))) or b"{}")
            path=self.path.split("?",1)[0]
            if not path.endswith((":streamGenerateContent",":generateContent")):
                self.answer({"totalTokens":10})
                return
            observed.add("request")
            names = [f["name"] for group in request.get("tools", [])
                     for f in group.get("functionDeclarations", [])]
            replies = [part["functionResponse"] for msg in request.get("contents", [])
                       for part in msg["parts"] if "functionResponse" in part]
            part = {"text":"OK"}
            if names and all(any(name.endswith(tool) for name in names) for tool in scenario.tools):
                observed.add("discovered")
                todo = scenario.next(replies)
                if todo is None:
                    observed.add("accepted")
                else:
                    tool, args = todo
                    found = next(name for name in names if name.endswith(tool))
                    part = {"functionCall":{"name":found, "args":args}}
            self.answer({"candidates":[{"content":{"role":"model","parts":[part]},"finishReason":"STOP","index":0}],
                         "usageMetadata":{"promptTokenCount":11,"candidatesTokenCount":4,"totalTokenCount":15}},
                        path.endswith(":streamGenerateContent"))
    with (http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler) as server,
          tempfile.TemporaryDirectory(dir=Path.home()) as work):
        threading.Thread(target=server.serve_forever,daemon=True).start()
        env={**os.environ, "GOOGLE_GEMINI_BASE_URL":f"http://127.0.0.1:{server.server_port}",
             "GEMINI_API_KEY":"offline-fixture","NO_PROXY":"127.0.0.1"}
        policy=Path(work) / "fixture.toml"
        policy.write_text(f'[[rule]]\ntoolName = {json.dumps(scenario.tools)}\nmcpName = "{target}"\ndecision = "allow"\npriority = 100\n')
        try:
            result=subprocess.run(["gemini","--policy",policy,"--allowed-mcp-server-names",target,
                "-m","gemini-2.5-flash","-p",scenario.command,
                "--output-format","json"],capture_output=True,text=True,env=env,timeout=30)
        finally:
            server.shutdown()
    assert result.returncode == 0 and "accepted" in observed, (result.returncode,sorted(observed))
    print(f"PASS Gemini CLI connected only {target} and invoked {scenario.tools} with loopback instructions")


def claude(business,params):
    scenario = Scenario(business, params)
    prefix = "mcp__miy_business__" if business else "mcp__miy_app__"
    allowed = [prefix + tool for tool in scenario.tools]
    observed=set()
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self,*args):
            pass
        def answer(self,doc,ctype="application/json"):
            data=doc if isinstance(doc,bytes) else json.dumps(doc).encode()
            self.send_response(200)
            self.send_header("content-type",ctype)
            self.send_header("content-length",str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        def do_GET(self):
            self.answer({})
        def do_POST(self):
            body=json.loads(self.rfile.read(int(self.headers["content-length"])))
            if not self.path.split("?",1)[0].endswith("/v1/messages"):
                self.answer({"input_tokens":1})
                return
            observed.add("messages")
            names={item.get("name") for item in body.get("tools",[])}
            use=False
            if set(allowed).issubset(names):
                observed.add("discovered")
                replies = [part.get("content") for msg in body["messages"] if isinstance(msg["content"],list)
                           for part in msg["content"] if part.get("tool_use_id","").startswith("toolu_miy")]
                todo = scenario.next(replies)
                if todo is None:
                    observed.add("accepted")
                else:
                    tool, args = todo
                    use=True
            content=({"type":"tool_use","id":f"toolu_miy{scenario.steps}","name":prefix+tool,"input":{}}
                     if use else {"type":"text","text":""})
            stop="tool_use" if use else "end_turn"
            msg={"type":"message","id":"msg_fixture","role":"assistant","model":body["model"],
                 "content":[],"stop_reason":None,"stop_sequence":None,"usage":{"input_tokens":10,"output_tokens":1}}
            if not body.get("stream"):
                msg.update(content=[{**content,**({"input":args} if use else {"text":"OK"})}],stop_reason=stop)
                self.answer(msg)
                return
            delta={"type":"input_json_delta","partial_json":json.dumps(args)} if use else {"type":"text_delta","text":"OK"}
            frames=[
                {"type":"message_start","message":msg},
                {"type":"content_block_start","index":0,"content_block":content},
                {"type":"content_block_delta","index":0,"delta":delta},
                {"type":"content_block_stop","index":0},
                {"type":"message_delta","delta":{"stop_reason":stop,"stop_sequence":None},"usage":{"output_tokens":2}},
                {"type":"message_stop"}]
            self.answer("".join("event: "+item["type"]+"\ndata: "+json.dumps(item)+"\n\n" for item in frames).encode(),
                        "text/event-stream")
    with http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler) as server:
        threading.Thread(target=server.serve_forever,daemon=True).start()
        env={**os.environ,"ANTHROPIC_BASE_URL":f"http://127.0.0.1:{server.server_port}",
             "ANTHROPIC_API_KEY":"offline-fixture","ENABLE_TOOL_SEARCH":"false","NO_PROXY":"127.0.0.1"}
        try:
            result=subprocess.run(["claude","-p",scenario.command,"--output-format","json",
                    "--tools","","--strict-mcp-config","--mcp-config",str(Path.cwd()/".mcp.json"),
                    "--allowedTools",*allowed,"--no-session-persistence","--max-turns","7"],
                    capture_output=True,env=env,timeout=35)
        finally:
            server.shutdown()
        assert result.returncode==0 and "accepted" in observed, (result.returncode,sorted(observed))
        print(f"PASS Claude Code with loopback instructions discovered and invoked {allowed}")


if __name__ == "__main__":
    main()
