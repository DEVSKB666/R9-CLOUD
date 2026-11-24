#!/usr/bin/env python3
"""Private, bounded TCP relay; PostgreSQL TLS stays end-to-end with the client."""
import argparse
import asyncio
import ipaddress
import re
import signal
import socket


async def serve(args):
    allowed = ipaddress.ip_network(args.allow)
    listen = ipaddress.ip_address(args.listen)
    if allowed.version != 4 or not allowed.is_private or allowed.prefixlen < 16 or not listen.is_private or listen not in allowed:
        raise ValueError("Relay must bind inside its private client network")
    if not re.fullmatch(r"db\.[a-z0-9]{20}\.supabase\.co", args.upstream):
        raise ValueError("Only a fixed Supabase database hostname is allowed")
    active = set()

    async def pump(reader, writer):
        while chunk := await reader.read(32768):
            writer.write(chunk)
            await writer.drain()

    async def accept(reader, writer):
        peer = writer.get_extra_info("peername")
        task = asyncio.current_task()
        upstream = None
        streams = []
        try:
            if not peer or ipaddress.ip_address(peer[0]) not in allowed or len(active) >= args.connections:
                return
            active.add(task)
            remote, upstream = await asyncio.wait_for(
                asyncio.open_connection(args.upstream, 5432, family=socket.AF_INET6, limit=65536),
                timeout=10,
            )
            streams = [asyncio.create_task(pump(reader, upstream)), asyncio.create_task(pump(remote, writer))]
            await asyncio.wait(streams, return_when=asyncio.FIRST_COMPLETED)
        except (OSError, TimeoutError, ConnectionError):
            # Never log protocol bytes, credentials, or database results.
            pass
        finally:
            for stream in streams:
                stream.cancel()
            if streams:
                await asyncio.gather(*streams, return_exceptions=True)
            for stream in (upstream, writer):
                if stream:
                    stream.close()
                    try:
                        await asyncio.wait_for(stream.wait_closed(), timeout=1)
                    except (OSError, TimeoutError, ConnectionError):
                        pass
            active.discard(task)

    server = await asyncio.start_server(accept, args.listen, args.port, limit=65536, backlog=32)
    stop = asyncio.Event()
    loop = asyncio.get_running_loop()
    for sig in (signal.SIGINT, signal.SIGTERM):
        loop.add_signal_handler(sig, stop.set)
    print("SampleVault private database relay ready", flush=True)
    async with server:
        await stop.wait()
    for task in list(active):
        task.cancel()
    if active:
        await asyncio.gather(*list(active), return_exceptions=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--listen", required=True)
    parser.add_argument("--allow", required=True)
    parser.add_argument("--upstream", required=True)
    parser.add_argument("--port", type=int, default=15432)
    parser.add_argument("--connections", type=int, default=24)
    options = parser.parse_args()
    if not 1 <= options.connections <= 24 or not 1024 <= options.port <= 65535:
        parser.error("Invalid bounded relay configuration")
    asyncio.run(serve(options))
