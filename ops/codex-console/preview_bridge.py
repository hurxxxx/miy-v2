"""Relay one browser connection to the native listener inside its own container."""

import asyncio
import sys


async def copy(source, destination):
    while data := await source.read(65536):
        destination.write(data)
        await destination.drain()
    if destination.can_write_eof():
        destination.write_eof()


async def main():
    loop = asyncio.get_running_loop()
    stdin = asyncio.StreamReader()
    in_pipe, _ = await loop.connect_read_pipe(
        lambda: asyncio.StreamReaderProtocol(stdin), sys.stdin.buffer
    )
    out_pipe, flow = await loop.connect_write_pipe(
        asyncio.streams.FlowControlMixin, sys.stdout.buffer
    )
    stdout = asyncio.StreamWriter(out_pipe, flow, None, loop)
    try:
        reader, writer = await asyncio.open_connection("127.0.0.1", int(sys.argv[1]))
        downstream = asyncio.create_task(copy(stdin, writer))
        try:
            await copy(reader, stdout)
        finally:
            downstream.cancel()
            await asyncio.gather(downstream, return_exceptions=True)
            writer.close()
    finally:
        in_pipe.close()
        out_pipe.close()


asyncio.run(main())
