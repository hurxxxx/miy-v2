"""Asynchronous Codex JSON-RPC connection. Only typed operations enter from the web."""

import asyncio
import json


class Failure(Exception):
    def __init__(self, message, status=409):
        super().__init__(message)
        self.status = status


class RpcRejected(Failure):
    """The native server explicitly rejected this RPC."""


class Rpc:
    def __init__(self, process, on_event, on_request):
        self.process = process
        self.pending = {}
        self.sequence = 0
        self.on_event = on_event
        self.on_request = on_request
        self.reader = asyncio.create_task(self.read())

    @classmethod
    async def start(cls, argv, on_event, on_request, env=None):
        process = await asyncio.create_subprocess_exec(
            *argv,
            stdin=asyncio.subprocess.PIPE,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.DEVNULL,
            limit=96 << 20,
            env=env,
        )
        rpc = cls(process, on_event, on_request)
        try:
            await rpc.call(
                "initialize",
                {
                    "clientInfo": {"name": "miy_console", "version": "1"},
                    "capabilities": {"experimentalApi": True},
                },
            )
            await rpc.send({"method": "initialized"})
        except BaseException:
            await rpc.close()
            raise
        return rpc

    async def send(self, message):
        self.process.stdin.write(json.dumps(message).encode() + b"\n")
        await self.process.stdin.drain()

    async def call(self, method, params, timeout=40):
        self.sequence += 1
        seq = self.sequence
        future = asyncio.get_running_loop().create_future()
        self.pending[seq] = future
        try:
            await self.send({"id": seq, "method": method, "params": params})
            return await asyncio.wait_for(future, timeout)
        finally:
            self.pending.pop(seq, None)

    async def read(self):
        try:
            while line := await self.process.stdout.readline():
                msg = json.loads(line)
                if "method" in msg:
                    if "id" in msg:
                        await self.on_request(self, msg)
                    else:
                        self.on_event(msg["method"], msg.get("params") or {})
                elif (future := self.pending.get(msg.get("id"))) and not future.done():
                    if "error" in msg:
                        # Native errors can contain command output or account information.
                        future.set_exception(
                            RpcRejected(f"Codex 요청 실패 ({msg['error'].get('code')})")
                        )
                    else:
                        future.set_result(msg["result"])
        finally:
            for future in self.pending.values():
                if not future.done():
                    future.set_exception(
                        Failure("Codex 연결이 종료됐습니다. 대화를 다시 열어 주세요.")
                    )
            self.on_event("disconnected", {})

    async def close(self):
        if self.process.stdin:
            self.process.stdin.close()
        try:
            await asyncio.wait_for(self.process.wait(), 3)
        except TimeoutError:
            self.process.kill()
            await self.process.wait()
        await asyncio.gather(self.reader, return_exceptions=True)
